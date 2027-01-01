#include "shape.hpp"
#include "bounded_mesh.hpp"
#include "steady_copy.hpp"
#include "failure.hpp"
#include "fillet_corner.hpp"
#include "section_match.hpp"
#include "BRepAlgoAPI_Common.hxx"
#include "BRepBuilderAPI_Copy.hxx"
#include "BRepAlgoAPI_Cut.hxx"
#include "BRepAlgoAPI_Defeaturing.hxx"
#include "BRepAlgoAPI_Fuse.hxx"
#include "BRepAlgoAPI_Splitter.hxx"
#include <BOPAlgo_Alerts.hxx>
#include <BOPAlgo_PaveFiller.hxx>
#include <BRepAlgoAPI_Algo.hxx>
#include "BRepPrimAPI_MakeCone.hxx"
#include "BRepPrimAPI_MakeCylinder.hxx"
#include <BRepBndLib.hxx>
#include <BRepGProp.hxx>
#include <BRepGProp_Domain.hxx>
#include <BRepGProp_Face.hxx>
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
#include <BRepLProp_SLProps.hxx>
#include <BRepLib_CheckCurveOnSurface.hxx>
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Curve2d.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <Message_ProgressIndicator.hxx>
#include <BRepOffsetAPI_MakeOffset.hxx>
#include <ShapeFix_Shell.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <ChFi3d.hxx>
#include <GCPnts_AbscissaPoint.hxx>
#include <ElSLib.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <GeomAPI_IntCS.hxx>
#include <Geom_Plane.hxx>
#include <GProp_GProps.hxx>
#include <Extrema_ExtCC.hxx>
#include <Extrema_POnCurv.hxx>
#include <GeomAdaptor_Curve.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_Circle.hxx>
#include <Geom_ConicalSurface.hxx>
#include <Geom_Curve.hxx>
#include <Geom_CylindricalSurface.hxx>
#include <Geom_Ellipse.hxx>
#include <Geom_Line.hxx>
#include <Geom_OffsetSurface.hxx>
#include <Geom_RectangularTrimmedSurface.hxx>
#include <Geom_OffsetCurve.hxx>
#include <cstdint>
#include <gp_Pln.hxx>
#include <unordered_map>
#include <Geom_Plane.hxx>
#include <Geom_Surface.hxx>
#include <Geom_SweptSurface.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <BRep_Builder.hxx>
#include <BRep_CurveRepresentation.hxx>
#include <BRep_GCurve.hxx>
#include <BRep_PointRepresentation.hxx>
#include <BRep_TEdge.hxx>
#include <BRep_TFace.hxx>
#include <BRep_TVertex.hxx>
#include <BRep_Tool.hxx>
#include <TopoDS_Shell.hxx>
#include <gp_Lin.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <Poly_Triangulation.hxx>
#include <Poly_TriangulationParameters.hxx>
#include <TopExp.hxx>
#include <TopLoc_Location.hxx>
#include <Standard_ConstructionError.hxx>
#include <Standard_Failure.hxx>
#include <Standard_NullObject.hxx>
#include <StdFail_NotDone.hxx>
#include <math.hxx>
#include <math_Vector.hxx>
#include <NCollection_Array1.hxx>
#include <TopoDS_Iterator.hxx>
#include <NCollection_DataMap.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <math.hxx>
#include <math_Vector.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <functional>
#include <iterator>
#include <memory>
#include <sstream>
#include <string>
#include <numeric>
#include <utility>
#include <vector>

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

bool is_within_reach(const TopoDS_Shape &shape) {
  for (TopExp_Explorer it(shape, TopAbs_VERTEX); it.More(); it.Next()) {
    const gp_Pnt at = BRep_Tool::Pnt(TopoDS::Vertex(it.Current()));
    for (const double along : {at.X(), at.Y(), at.Z()}) {
      if (!std::isfinite(along) || Precision::IsInfinite(along)) {
        return false;
      }
    }
  }
  return true;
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

void FilletBuilder::add_edge(double radius, const Edge &edge) {
  make_fillet.Add(radius, edge.edge);
}

void FilletBuilder::add_changing(double first, double last, const Edge &edge) {
  make_fillet.Add(edge.edge);
  const int contour = make_fillet.Contour(edge.edge);
  // An edge joining its faces smoothly gets no contour, as in add_edge.
  if (contour == 0) {
    return;
  }
  // A closed chain gives one vertex for both ends, so the second radius would replace the first.
  if (make_fillet.Closed(contour)) {
    throw Standard_ConstructionError("a closed chain has no ends");
  }
  make_fillet.SetRadius(first, contour, make_fillet.FirstVertex(contour));
  make_fillet.SetRadius(last, contour, make_fillet.LastVertex(contour));
}

Shape FilletBuilder::build() {
  Shape result = built_shape(make_fillet);
  unwind_corner_edges(body, result.shape);
  return result;
}

// ChamferBuilder

void ChamferBuilder::add_edge(double distance, const Edge &edge) {
  make_chamfer.Add(distance, edge.edge);
}

void ChamferBuilder::add_two_distances(double on_face, double other,
                                       const Edge &edge, const Face &face) {
  make_chamfer.Add(on_face, other, edge.edge, face.face);
}

void ChamferBuilder::add_angle(double on_face, double angle, const Edge &edge,
                               const Face &face) {
  make_chamfer.AddDA(on_face, angle, edge.edge, face.face);
}

Shape ChamferBuilder::build() { return built_shape(make_chamfer); }

// ShellBuilder

ShellBuilder ShellBuilder::create(const Shape &shape) {
  ShellBuilder builder;
  builder.shape = shape.shape;
  return builder;
}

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

void ShellBuilder::set_order(unsigned order) { this->order = order; }

void ShellBuilder::set_most_probes(size_t most_probes) { this->most_probes = most_probes; }

Shape ShellBuilder::build() {
  // The squares of such a thickness overflow, and the kernel reads a curve it never made.
  if (!std::isfinite(offset) || Precision::IsInfinite(offset)) {
    throw Standard_ConstructionError("The thickness is infinite");
  }
  copy = std::make_shared<TopologyCopy>(
      steady_copy(shape, faces_to_remove, offset, tolerance, order, most_probes));
  NCollection_List<TopoDS_Shape> opened;
  for (const TopoDS_Shape &face : faces_to_remove) {
    opened.Append(copy->copied(face));
  }
  maker = std::make_shared<BRepOffsetAPI_MakeThickSolid>();
  maker->MakeThickSolidByJoin(copy->copied(shape), opened, offset, tolerance,
                              BRepOffset_Skin, intersect_all, false,
                              sharp_joins ? GeomAbs_Intersection
                                          : GeomAbs_Arc);
  Shape result = built_shape(*maker);
  kept.Clear();
  TopExp::MapShapes(result.shape, kept);
  return result;
}

ShapeList ShellBuilder::modified(const Shape &sub) const {
  const TopoDS_Shape image = copy ? copy->copied(sub.shape) : TopoDS_Shape();
  if (image.IsNull()) {
    return {};
  }
  ShapeList list = shape::modified(maker.get(), Shape{image});
  if (list.shapes.empty() && kept.Contains(image)) {
    list.shapes.push_back(Shape{image});
  }
  return list;
}

ShapeList ShellBuilder::generated(const Shape &sub) const {
  const TopoDS_Shape image = copy ? copy->copied(sub.shape) : TopoDS_Shape();
  return image.IsNull() ? ShapeList{} : shape::generated(maker.get(), Shape{image});
}

bool ShellBuilder::is_deleted(const Shape &sub) const {
  const TopoDS_Shape image = copy ? copy->copied(sub.shape) : TopoDS_Shape();
  return !image.IsNull() && shape::is_deleted(maker.get(), Shape{image});
}

ShapeList ShellBuilder::made_faces() const {
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> given;
  for (TopExp_Explorer it(shape, TopAbs_FACE); copy && it.More(); it.Next()) {
    given.Add(copy->copied(it.Current()));
  }
  ShapeList made;
  for (const TopoDS_Shape &sub : kept) {
    if (sub.ShapeType() == TopAbs_FACE && !given.Contains(sub)) {
      made.shapes.push_back(Shape{sub});
    }
  }
  return made;
}

// Shape

Shape Shape::clone() const { return *this; }

Shape Shape::deep_copy() const {
  BRepBuilderAPI_Copy copy(shape, true, false);
  return built_shape(copy);
}

ShapeState ShapeState::create(const Shape &shape) {
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> subshapes;
  TopExp::MapShapes(shape.shape, subshapes, false, false);
  ShapeState state;
  for (const TopoDS_Shape &sub : subshapes) {
    if (Handle(BRep_TVertex) vertex = Handle(BRep_TVertex)::DownCast(sub.TShape());
        !vertex.IsNull()) {
      std::vector<double> parameters;
      for (const auto &point : vertex->Points()) {
        parameters.push_back(point->Parameter());
      }
      state.vertices.push_back({vertex, vertex->Pnt(), vertex->Tolerance(),
                                vertex->Points(), std::move(parameters)});
    } else if (Handle(BRep_TEdge) edge = Handle(BRep_TEdge)::DownCast(sub.TShape());
               !edge.IsNull()) {
      // The kernel changes a curve's range and continuity in place, so the list holds copies.
      NCollection_List<Handle(BRep_CurveRepresentation)> curves;
      for (const auto &curve : edge->Curves()) {
        curves.Append(curve->Copy());
      }
      state.edges.push_back({edge, edge->Tolerance(), edge->SameParameter(),
                             edge->SameRange(), curves});
    } else if (Handle(BRep_TFace) face = Handle(BRep_TFace)::DownCast(sub.TShape());
               !face.IsNull()) {
      state.faces.push_back({face, face->Tolerance()});
    }
  }
  return state;
}

void ShapeState::restore() const {
  for (const VertexState &saved : vertices) {
    saved.vertex->Pnt(saved.point);
    saved.vertex->Tolerance(saved.tolerance);
    saved.vertex->ChangePoints() = saved.points;
    std::size_t index = 0;
    for (const auto &point : saved.points) {
      point->Parameter(saved.parameters[index++]);
    }
  }
  for (const EdgeState &saved : edges) {
    saved.edge->Tolerance(saved.tolerance);
    saved.edge->SameParameter(saved.same_parameter);
    saved.edge->SameRange(saved.same_range);
    auto &curves = saved.edge->ChangeCurves();
    curves.Clear();
    for (const auto &curve : saved.curves) {
      curves.Append(curve->Copy());
    }
  }
  for (const FaceState &saved : faces) {
    saved.face->Tolerance(saved.tolerance);
  }
}

FilletBuilder Shape::fillet() const {
  return FilletBuilder{shape, MakeFillet(shape)};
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
  if (!is_within_reach(shape) || !is_within_reach(other.shape)) {
    throw_not_done(common);
  }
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
// Its one node is a point of the face's surface.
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

// Marks the faces the mesher left out, since meshing one again can hang the kernel.
void mark_left_out(const TopoDS_Shape &shape, double deflection) {
  const BRep_Builder builder;
  for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
    const TopoDS_Face &face = TopoDS::Face(it.Current());
    TopLoc_Location loc;
    if (BRep_Tool::Triangulation(face, loc).IsNull()) {
      builder.UpdateFace(face, left_out(face, deflection));
    }
  }
}

void mesh_faces(const TopoDS_Shape &shape, double deflection) {
  BRepMesh_IncrementalMesh mesher(shape, mapped_parameters(deflection));
  mark_left_out(shape, deflection);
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

bool Shape::triangulate_bounded(double deflection) const {
  if (!holds_triangulation(shape, deflection)) {
    mesh_bounded(shape, mapped_parameters(deflection));
    mark_left_out(shape, deflection);
  }
  return holds_bounded(shape);
}

PlannedMesh Shape::triangulate_exact(double deflection, double most) const {
  const PlannedMesh planned = mesh_exact(shape, mapped_parameters(deflection), most);
  if (planned.all < RealLast() && planned.all <= most) {
    mark_left_out(shape, deflection);
  }
  return planned;
}

bool Shape::triangulated(double deflection) const {
  return holds_triangulation(shape, deflection);
}

// Whether the triangles of a meshed `face` end at its edges and nowhere else. It compares numbers of nodes, no places.
static bool ends_at_edges(const TopoDS_Face &face) {
  TopLoc_Location location;
  const Handle(Poly_Triangulation) &mesh = BRep_Tool::Triangulation(face, location);
  if (mesh.IsNull() || mesh->NbTriangles() == 0) {
    return false;
  }
  // The nodes along a degenerate edge, as at the tip of a cone, are one point.
  std::vector<int> node(static_cast<size_t>(mesh->NbNodes()) + 1);
  std::iota(node.begin(), node.end(), 0);
  const auto line = [&](int a, int b) { return std::pair<int, int>(std::minmax(node[a], node[b])); };
  std::vector<std::pair<int, int>> outline;
  std::vector<std::pair<Handle(Poly_PolygonOnTriangulation), bool>> polygons;
  for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
    const TopoDS_Edge &edge = TopoDS::Edge(it.Current());
    if (edge.Orientation() != TopAbs_FORWARD && edge.Orientation() != TopAbs_REVERSED) {
      continue;
    }
    const Handle(Poly_PolygonOnTriangulation) polygon = BRep_Tool::PolygonOnTriangulation(edge, mesh, location);
    const bool is_point = BRep_Tool::Degenerated(edge);
    if (polygon.IsNull()) {
      if (is_point) {
        continue;
      }
      return false;
    }
    if (is_point) {
      for (int i = 2; i <= polygon->NbNodes(); ++i) {
        node[polygon->Node(i)] = node[polygon->Node(1)];
      }
    }
    polygons.emplace_back(polygon, is_point);
  }
  for (const auto &[polygon, is_point] : polygons) {
    for (int i = 2; !is_point && i <= polygon->NbNodes(); ++i) {
      outline.push_back(line(polygon->Node(i - 1), polygon->Node(i)));
    }
  }
  std::vector<std::pair<int, int>> sides;
  for (int i = 1; i <= mesh->NbTriangles(); ++i) {
    int a, b, c;
    mesh->Triangle(i).Get(a, b, c);
    for (const auto &side : {line(a, b), line(b, c), line(c, a)}) {
      if (side.first != side.second) {
        sides.push_back(side);
      }
    }
  }
  // Two triangles share each side inside the face, so the ones left over are its end.
  std::sort(sides.begin(), sides.end());
  std::vector<std::pair<int, int>> ends;
  for (size_t i = 0; i < sides.size();) {
    size_t next = i;
    while (next < sides.size() && sides[next] == sides[i]) {
      ++next;
    }
    if ((next - i) % 2 == 1) {
      ends.push_back(sides[i]);
    }
    i = next;
  }
  std::sort(outline.begin(), outline.end());
  return ends == outline;
}

bool Shape::meshes_to_edges(double deflection) const {
  BRepBuilderAPI_Copy copy(shape, true, false);
  const Shape meshed = built_shape(copy);
  mesh_faces(meshed.shape, deflection);
  for (TopExp_Explorer it(meshed.shape, TopAbs_FACE); it.More(); it.Next()) {
    if (!ends_at_edges(TopoDS::Face(it.Current()))) {
      return false;
    }
  }
  return true;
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
    // A degenerate edge, as at the tip of a cone, is one point and keeps an empty span.
    bool done = BRep_Tool::Degenerated(edge.edge);
    if (!done && edge_face_map.Contains(edge.edge)) {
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
      // Fall back to sampling the 3D curve.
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

// Whether `surface` runs along a curve of several polynomial pieces.
static bool runs_along_pieces(Handle(Geom_Surface) surface) {
  for (;;) {
    if (const auto trimmed = Handle(Geom_RectangularTrimmedSurface)::DownCast(surface)) {
      surface = trimmed->BasisSurface();
    } else if (const auto offset = Handle(Geom_OffsetSurface)::DownCast(surface)) {
      surface = offset->BasisSurface();
    } else {
      break;
    }
  }
  const auto swept = Handle(Geom_SweptSurface)::DownCast(surface);
  if (swept.IsNull()) {
    return false;
  }
  Handle(Geom_Curve) curve = swept->BasisCurve();
  while (const auto trimmed = Handle(Geom_TrimmedCurve)::DownCast(curve)) {
    curve = trimmed->BasisCurve();
  }
  const auto pieces = Handle(Geom_BSplineCurve)::DownCast(curve);
  return !pieces.IsNull() && pieces->NbKnots() > 2;
}

namespace {
// Where a curve or surface passes from one polynomial to the next, both ends included.
using Breaks = std::vector<double>;

// The volume of `shape` and its first moments about `about`, summed over its faces piece by piece.
struct PiecewiseVolume {
  gp_Pnt about;
  double volume = 0.0;
  gp_XYZ moments = gp_XYZ(0.0, 0.0, 0.0);

  // The sums over one range by Gauss's rule, `at` giving the value of each place in it.
  template <typename F>
  static std::array<double, 4> gauss(double from, double to, int order, F at) {
    static const Rule short_rule(12), long_rule(24);
    const Rule &rule = order <= 12 ? short_rule : long_rule;
    const double middle = 0.5 * (from + to), half = 0.5 * (to - from);
    std::array<double, 4> sums{};
    for (int i = 1; i <= rule.points.Length(); ++i) {
      const std::array<double, 4> value = at(middle + half * rule.points(i));
      for (int k = 0; k < 4; ++k) {
        sums[k] += value[k] * rule.weights(i) * half;
      }
    }
    return sums;
  }

  void add_face(const TopoDS_Face &face) {
    const BRepAdaptor_Surface surface(face);
    const Breaks by_u = breaks(surface.NbUIntervals(GeomAbs_CN),
                               [&](NCollection_Array1<double> &at) { surface.UIntervals(at, GeomAbs_CN); });
    const Breaks by_v = breaks(surface.NbVIntervals(GeomAbs_CN),
                               [&](NCollection_Array1<double> &at) { surface.VIntervals(at, GeomAbs_CN); });
    // Each step along an edge sums over a whole strip of the face, so the strips run the way with fewer pieces.
    const bool up = by_v.size() < by_u.size();
    const Breaks &across = up ? by_v : by_u, &along = up ? by_u : by_v;
    // Summing over strips of v goes round the face the other way.
    const double sign = (face.Orientation() == TopAbs_REVERSED) == up ? 1.0 : -1.0;
    // The cones from `about` over the strip at `step` between the first place across and `to`.
    const auto strip = [&](double to, double step) {
      std::array<double, 4> sums{};
      const int order = across.size() > 2 ? 12 : 24;
      const auto cone = [&](double at) {
        gp_Pnt point;
        gp_Vec du, dv;
        surface.D1(up ? step : at, up ? at : step, point, du, dv);
        const gp_XYZ out = point.XYZ() - about.XYZ();
        const double third = out.Dot(du.XYZ().Crossed(dv.XYZ())) / 3.0;
        return std::array<double, 4>{third, 0.75 * third * out.X(), 0.75 * third * out.Y(), 0.75 * third * out.Z()};
      };
      for (std::size_t i = 0; i + 1 < across.size(); ++i) {
        const bool last = i + 2 == across.size();
        if (to <= across[i] && i > 0) {
          break;
        }
        const std::array<double, 4> part = gauss(across[i], last ? to : std::min(to, across[i + 1]), order, cone);
        for (int k = 0; k < 4; ++k) {
          sums[k] += part[k];
        }
      }
      return sums;
    };
    const TopoDS_Face forward = TopoDS::Face(face.Oriented(TopAbs_FORWARD));
    for (TopExp_Explorer edges(forward, TopAbs_EDGE); edges.More(); edges.Next()) {
      const TopoDS_Edge &edge = TopoDS::Edge(edges.Current());
      if (edge.Orientation() != TopAbs_FORWARD && edge.Orientation() != TopAbs_REVERSED) {
        continue;
      }
      const BRepAdaptor_Curve2d curve(edge, forward);
      const double turn = edge.Orientation() == TopAbs_REVERSED ? -sign : sign;
      const bool line = curve.GetType() == GeomAbs_Line;
      // A line across takes no step along the face.
      if (line && std::abs(up ? curve.Line().Direction().X() : curve.Line().Direction().Y()) < 1e-14) {
        continue;
      }
      const auto along_at = [&](double l) {
        const gp_Pnt2d place = curve.Value(l);
        return up ? place.X() : place.Y();
      };
      const Breaks at = split(breaks(curve.NbIntervals(GeomAbs_CN),
                                     [&](NCollection_Array1<double> &out) { curve.Intervals(out, GeomAbs_CN); }),
                              along, along_at);
      const int order = line && at.size() > 2 ? 12 : 24;
      for (std::size_t i = 0; i + 1 < at.size(); ++i) {
        const std::array<double, 4> part = gauss(at[i], at[i + 1], order, [&](double l) {
          gp_Pnt2d place;
          gp_Vec2d step;
          curve.D1(l, place, step);
          std::array<double, 4> value = up ? strip(place.Y(), place.X()) : strip(place.X(), place.Y());
          for (double &v : value) {
            v *= up ? step.X() : step.Y();
          }
          return value;
        });
        volume += turn * part[0];
        moments += gp_XYZ(part[1], part[2], part[3]) * turn;
      }
    }
  }

private:
  struct Rule {
    math_Vector points, weights;
    explicit Rule(int order) : points(1, order), weights(1, order) {
      math::GaussPoints(order, points);
      math::GaussWeights(order, weights);
    }
  };

  template <typename F> static Breaks breaks(int pieces, F read) {
    NCollection_Array1<double> at(1, pieces + 1);
    read(at);
    return Breaks(at.begin(), at.end());
  }

  // The places `at` along an edge and those between them where `value` passes one of `borders`.
  template <typename F> static Breaks split(const Breaks &at, const Breaks &borders, F value) {
    Breaks all{at.front()};
    double from = value(at.front());
    for (std::size_t i = 1; i < at.size(); ++i) {
      const double to = value(at[i]);
      const auto first = std::upper_bound(borders.begin(), borders.end(), std::min(from, to));
      const auto last = std::lower_bound(first, borders.end(), std::max(from, to));
      const std::size_t before = all.size();
      for (auto border = first; border < last; ++border) {
        double low = at[i - 1], high = at[i];
        for (int step = 0; step < 50; ++step) {
          const double middle = 0.5 * (low + high);
          ((value(middle) < *border) == (from < to) ? low : high) = middle;
        }
        all.push_back(high);
      }
      if (from > to) {
        std::reverse(all.begin() + static_cast<std::ptrdiff_t>(before), all.end());
      }
      all.push_back(at[i]);
      from = to;
    }
    return all;
  }
};
} // namespace

// The volume of `shape` in the last and its centroid in the first three numbers of `out`.
static void measure_volume(const TopoDS_Shape &shape, double *out) {
  bool pieces = false;
  for (TopExp_Explorer faces(shape, TopAbs_FACE); faces.More() && !pieces; faces.Next()) {
    pieces = runs_along_pieces(BRep_Tool::Surface(TopoDS::Face(faces.Current())));
  }
  gp_Pnt centroid;
  if (pieces) {
    // The kernel's integral takes a whole side for one polynomial, up to 0.2 % off where it runs along several.
    PiecewiseVolume sum{BRep_Tool::Pnt(TopoDS::Vertex(TopExp_Explorer(shape, TopAbs_VERTEX).Current()))};
    for (TopExp_Explorer faces(shape, TopAbs_FACE); faces.More(); faces.Next()) {
      const TopoDS_Face &face = TopoDS::Face(faces.Current());
      if (face.Orientation() == TopAbs_FORWARD || face.Orientation() == TopAbs_REVERSED) {
        sum.add_face(face);
      }
    }
    centroid = sum.volume == 0.0 ? sum.about : gp_Pnt(sum.about.XYZ() + sum.moments / sum.volume);
    out[3] = sum.volume;
  } else {
    GProp_GProps props;
    BRepGProp::VolumeProperties(shape, props);
    centroid = props.CentreOfMass();
    out[3] = props.Mass();
  }
  out[0] = centroid.X();
  out[1] = centroid.Y();
  out[2] = centroid.Z();
}

double Shape::volume() const {
  double out[4];
  measure_volume(shape, out);
  return out[3];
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

bool Shape::exact_box(double *out) const {
  Bnd_Box box;
  for (TopExp_Explorer it(shape, TopAbs_VERTEX); it.More(); it.Next()) {
    box.Add(BRep_Tool::Pnt(TopoDS::Vertex(it.Current())));
  }
  const auto widen = [&box](const TopoDS_Shape &part) {
    // The exact box is costly on curved faces, so one whose loose box adds nothing is skipped.
    Bnd_Box loose;
    BRepBndLib::Add(part, loose, false);
    if (loose.IsVoid()) {
      return;
    }
    if (!box.IsVoid()) {
      double b[6], l[6];
      box.Get(b[0], b[1], b[2], b[3], b[4], b[5]);
      loose.Get(l[0], l[1], l[2], l[3], l[4], l[5]);
      if (l[0] >= b[0] && l[1] >= b[1] && l[2] >= b[2] && l[3] <= b[3] && l[4] <= b[4] &&
          l[5] <= b[5]) {
        return;
      }
    }
    BRepBndLib::AddOptimal(part, box, false, false);
  };
  for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
    widen(it.Current());
  }
  for (TopExp_Explorer it(shape, TopAbs_EDGE, TopAbs_FACE); it.More(); it.Next()) {
    widen(it.Current());
  }
  if (box.IsVoid()) {
    return false;
  }
  box.Get(out[0], out[1], out[2], out[3], out[4], out[5]);
  return true;
}

namespace {
class StopIndicator : public Message_ProgressIndicator {
  const StopSignal &signal;

  bool UserBreak() override { return signal.stopped(); }
  void Show(const Message_ProgressScope &, const bool) override {}

public:
  explicit StopIndicator(const StopSignal &signal) : signal(signal) {}
};
} // namespace

bool Shape::distance(const Shape &other, double *out,
                     const StopSignal *stop) const {
  occ::handle<Message_ProgressIndicator> indicator;
  if (stop != nullptr) {
    indicator = new StopIndicator(*stop);
  }
  BRepExtrema_DistShapeShape extrema;
  extrema.LoadS1(shape);
  extrema.LoadS2(other.shape);
  extrema.Perform(Message_ProgressIndicator::Start(indicator));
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

namespace {

using FaceMap = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

FaceMap faces_of(const TopoDS_Shape &shape) {
  FaceMap faces;
  TopExp::MapShapes(shape, TopAbs_FACE, faces);
  return faces;
}

bool on_same_surface(const TopoDS_Shape &a, const TopoDS_Shape &b) {
  TopLoc_Location at_a, at_b;
  const Handle(Geom_Surface) surface_a = BRep_Tool::Surface(TopoDS::Face(a), at_a);
  const Handle(Geom_Surface) surface_b = BRep_Tool::Surface(TopoDS::Face(b), at_b);
  return surface_a == surface_b && at_a == at_b;
}

bool on_same_side(const TopoDS_Shape &a, const TopoDS_Shape &b) {
  return a.Orientation() == b.Orientation() && on_same_surface(a, b);
}

// The area of those of `faces` that lie `where` `face` does.
double area_beside(const FaceMap &faces, const TopoDS_Shape &face,
                   bool (*where)(const TopoDS_Shape &, const TopoDS_Shape &)) {
  double area = 0.0;
  for (const TopoDS_Shape &other : faces) {
    if (where(other, face)) {
      GProp_GProps props;
      BRepGProp::SurfaceProperties(other, props);
      area += props.Mass();
    }
  }
  return area;
}

bool holds(const FaceMap &faces, const TopoDS_Shape &face) {
  const int index = faces.FindIndex(face);
  return index > 0 && faces(index).IsEqual(face);
}

// Whether a solid with the faces `cut`, which the kernel cut `other` from `body` as, holds material both have.
bool holds_shared(const FaceMap &cut, const TopoDS_Shape &body, const FaceMap &here,
                  const FaceMap &there) {
  for (const TopoDS_Shape &face : cut) {
    if (holds(here, face) && holds(there, face)) {
      return true;
    }
  }
  // The solid it was cut from would have left such a face in it.
  for (TopExp_Explorer solids(body, TopAbs_SOLID); solids.More(); solids.Next()) {
    const FaceMap own = faces_of(solids.Current());
    if (std::any_of(own.begin(), own.end(), [&](const TopoDS_Shape &f) { return holds(there, f); })
        && std::any_of(own.begin(), own.end(), [&](const TopoDS_Shape &f) {
             return std::any_of(cut.begin(), cut.end(),
                                [&](const TopoDS_Shape &c) { return on_same_side(c, f); });
           })) {
      return false;
    }
  }
  // Every face was trimmed: what a cut takes of one is what the trimming took, not what it left.
  for (const TopoDS_Shape &face : cut) {
    const double left = area_beside(there, face, on_same_side);
    if (left <= 0.0) {
      continue;
    }
    const double whole = area_beside(here, face, on_same_side);
    const double taken = area_beside(cut, face, on_same_side);
    if (taken > std::max(2.0 * std::abs(whole - left), std::min(whole, left) / 2.0)) {
      return true;
    }
  }
  return false;
}

// `cut`, what the kernel cut `other` from `body` as, without the solids that hold material both have.
TopoDS_Shape without_shared(const TopoDS_Shape &cut, const TopoDS_Shape &body,
                            const TopoDS_Shape &other) {
  const FaceMap here = faces_of(body);
  const FaceMap there = faces_of(other);
  TopoDS_Compound kept;
  BRep_Builder builder;
  builder.MakeCompound(kept);
  bool dropped = false;
  for (TopExp_Explorer solids(cut, TopAbs_SOLID); solids.More(); solids.Next()) {
    if (holds_shared(faces_of(solids.Current()), body, here, there)) {
      dropped = true;
    } else {
      builder.Add(kept, solids.Current());
    }
  }
  return dropped ? TopoDS_Shape(kept) : cut;
}

} // namespace

bool Shape::new_faces_bound(const Shape &before, const ShapeList &cuts, double tolerance) const {
  const FaceMap old = faces_of(before.shape);
  const FaceMap now = faces_of(shape);
  bool any = false;
  for (const TopoDS_Shape &face : now) {
    if (std::any_of(old.begin(), old.end(),
                    [&](const TopoDS_Shape &o) { return on_same_surface(o, face); })) {
      continue;
    }
    any = true;
    const double wanted = area_beside(now, face, on_same_surface);
    double found = 0.0;
    for (const Shape &cut : cuts.shapes) {
      for (TopExp_Explorer solids(cut.shape, TopAbs_SOLID); solids.More(); solids.Next()) {
        found += area_beside(faces_of(solids.Current()), face, on_same_surface);
      }
    }
    if (std::abs(found - wanted) > tolerance * wanted) {
      return false;
    }
  }
  return any;
}

ShapeList Shape::differences(const Shape &other) const {
  ShapeList list;
  if (!is_within_reach(shape) || !is_within_reach(other.shape)) {
    return list;
  }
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
    list.shapes.push_back(Shape{without_shared(forward.Shape(), shape, other.shape)});
    list.shapes.push_back(Shape{without_shared(backward.Shape(), other.shape, shape)});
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
  // Where the faces look inward, the kernel turns the whole shell around. A fillet of a solid with a turned shell comes
  // out open, so its faces go into a shell that looks outward itself.
  TopoDS_Shell outward;
  builder.MakeShell(outward);
  for (TopoDS_Iterator shells(solid); shells.More(); shells.Next()) {
    for (TopoDS_Iterator oriented(shells.Value()); oriented.More(); oriented.Next()) {
      builder.Add(outward, oriented.Value());
    }
  }
  outward.Closed(true);
  TopoDS_Solid result;
  builder.MakeSolid(result);
  builder.Add(result, outward);
  return Shape{result};
}

Shape Shape::from_face(const Face &face) { return Shape{face.face}; }

Shape Shape::from_edge(const Edge &edge) { return Shape{edge.edge}; }

Shape Shape::from_vertex(const Vertex &vertex) { return Shape{vertex.vertex}; }

Face Shape::as_face() const { return Face{TopoDS::Face(shape)}; }

Edge Shape::as_edge() const { return Edge{TopoDS::Edge(shape)}; }

Wire Shape::as_wire() const { return Wire{TopoDS::Wire(shape)}; }

Vertex Shape::as_vertex() const { return Vertex{TopoDS::Vertex(shape)}; }

// ShapeOperation

// The boolean of two shapes, left unfinished when one of them is out of reach.
template <typename Algo>
static ShapeOperation with_tool(const Shape &a, const Shape &b) {
  ShapeOperation op;
  op.maker = is_within_reach(a.shape) && is_within_reach(b.shape)
                 ? std::make_unique<Algo>(a.shape, b.shape)
                 : std::make_unique<Algo>();
  return op;
}

ShapeOperation ShapeOperation::fuse(const Shape &a, const Shape &b) {
  return with_tool<BRepAlgoAPI_Fuse>(a, b);
}

ShapeOperation ShapeOperation::subtract(const Shape &a, const Shape &b) {
  return with_tool<BRepAlgoAPI_Cut>(a, b);
}

ShapeOperation ShapeOperation::intersect(const Shape &a, const Shape &b) {
  return with_tool<BRepAlgoAPI_Common>(a, b);
}

template <typename Algo>
static ShapeOperation with_tools(const Shape &a, const ShapeList &tools,
                                 double fuzzy = 0.0, bool intact = false) {
  NCollection_List<TopoDS_Shape> arguments;
  arguments.Append(a.shape);
  NCollection_List<TopoDS_Shape> list;
  bool within_reach = is_within_reach(a.shape);
  for (const Shape &tool : tools.shapes) {
    list.Append(tool.shape);
    within_reach = within_reach && is_within_reach(tool.shape);
  }
  auto algo = std::make_unique<Algo>();
  if (!within_reach) {
    ShapeOperation unfinished;
    unfinished.maker = std::move(algo);
    return unfinished;
  }
  algo->SetArguments(arguments);
  algo->SetTools(list);
  if (fuzzy > 0.0) {
    algo->SetFuzzyValue(fuzzy);
  }
  algo->SetNonDestructive(intact);
  algo->Build();
  ShapeOperation op;
  op.maker = std::move(algo);
  return op;
}

ShapeOperation ShapeOperation::fuse_all(const Shape &a, const ShapeList &tools,
                                        double fuzzy) {
  return with_tools<BRepAlgoAPI_Fuse>(a, tools, fuzzy);
}

ShapeOperation ShapeOperation::fuse_all_intact(const Shape &a,
                                               const ShapeList &tools,
                                               double fuzzy) {
  return with_tools<BRepAlgoAPI_Fuse>(a, tools, fuzzy, true);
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

ShapeOperation ShapeOperation::remove_faces(const Shape &solid,
                                            const ShapeList &faces) {
  auto algo = std::make_unique<BRepAlgoAPI_Defeaturing>();
  algo->SetShape(solid.shape);
  for (const Shape &face : faces.shapes) {
    algo->AddFaceToRemove(face.shape);
  }
  algo->Build();
  ShapeOperation op;
  op.maker = std::move(algo);
  return op;
}

ShapeList ShapeOperation::unremoved_faces() const {
  ShapeList list;
  auto *removal = dynamic_cast<BRepAlgoAPI_Defeaturing *>(maker.get());
  if (!removal) {
    return list;
  }
  // The algorithm leaves a face it cannot remove and only warns of it.
  for (const occ::handle<Message_Alert> &alert :
       removal->GetReport()->GetAlerts(Message_Warning)) {
    const auto kept =
        occ::down_cast<BOPAlgo_AlertUnableToRemoveTheFeature>(alert);
    if (kept.IsNull()) {
      continue;
    }
    for (TopExp_Explorer it(kept->GetShape(), TopAbs_FACE); it.More();
         it.Next()) {
      list.shapes.push_back(Shape{it.Current()});
    }
  }
  return list;
}

namespace {
// The offset maker as a `BRepBuilderAPI_MakeShape`. It lists what a face, edge or corner became as
// generated from it, which is what the history of the other makers calls modified.
class FaceOffset : public BRepBuilderAPI_MakeShape {
public:
  FaceOffset(const TopoDS_Shape &solid, const ShapeList &faces,
             double distance) {
    offset.Initialize(solid, 0.0, 1.e-4, BRepOffset_Skin, false, false,
                      GeomAbs_Intersection);
    for (const auto &face : faces.shapes) {
      offset.SetOffsetOnFace(TopoDS::Face(face.shape), distance);
    }
    offset.MakeOffsetShape();
    if (offset.IsDone() && !offset.Shape().IsNull()) {
      myShape = offset.Shape();
      Done();
    }
  }

  const NCollection_List<TopoDS_Shape> &
  Generated(const TopoDS_Shape &) override {
    myGenerated.Clear();
    return myGenerated;
  }

  const NCollection_List<TopoDS_Shape> &
  Modified(const TopoDS_Shape &sub) override {
    images.Clear();
    for (const TopoDS_Shape &image : offset.Generated(sub)) {
      if (image.ShapeType() == sub.ShapeType()) {
        images.Append(image);
      }
    }
    return images;
  }

  bool IsDeleted(const TopoDS_Shape &sub) override {
    return Modified(sub).IsEmpty();
  }

private:
  BRepOffset_MakeOffset offset;
  NCollection_List<TopoDS_Shape> images;
};

// The solid between copies of faces and their offset. Its history modifies each face and edge into its copy
// and generates the offset face from each face.
class FaceThickening : public BRepBuilderAPI_MakeShape {
public:
  FaceThickening(const ShapeList &faces, double thickness) {
    TopoDS_Shell shell;
    const BRep_Builder builder;
    builder.MakeShell(shell);
    for (const auto &face : faces.shapes) {
      builder.Add(shell, TopoDS::Face(face.shape));
    }
    TopExp::MapShapes(shell, sources);
    // The kernel raises tolerances of the faces it is given, by millimetres when it fails.
    copy.Perform(shell, true, false);
    offset.Initialize(copy.Shape(), thickness, 1.e-4, BRepOffset_Skin, false, false,
                      GeomAbs_Intersection, true);
    offset.MakeOffsetShape();
    // Where faces twist the kernel closes gaps with tolerances of millimetres and calls the solid valid.
    if (offset.IsDone() && !offset.Shape().IsNull() &&
        BRep_Tool::MaxTolerance(offset.Shape(), TopAbs_VERTEX) < 0.01) {
      myShape = offset.Shape();
      Done();
    }
  }

  const NCollection_List<TopoDS_Shape> &
  Generated(const TopoDS_Shape &sub) override {
    myGenerated.Clear();
    if (sources.Contains(sub)) {
      for (const TopoDS_Shape &image : offset.Generated(copy.ModifiedShape(sub))) {
        myGenerated.Append(image);
      }
    }
    return myGenerated;
  }

  const NCollection_List<TopoDS_Shape> &
  Modified(const TopoDS_Shape &sub) override {
    images.Clear();
    if (sources.Contains(sub)) {
      images.Append(copy.ModifiedShape(sub));
    }
    return images;
  }

private:
  BRepBuilderAPI_Copy copy;
  BRepOffset_MakeOffset offset;
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> sources;
  NCollection_List<TopoDS_Shape> images;
};
} // namespace

ShapeOperation ShapeOperation::offset_faces(const Shape &solid,
                                            const ShapeList &faces,
                                            double distance) {
  ShapeOperation op;
  op.maker = std::make_unique<FaceOffset>(solid.shape, faces, distance);
  return op;
}

ShapeOperation ShapeOperation::thicken(const ShapeList &faces, double thickness) {
  ShapeOperation op;
  op.maker = std::make_unique<FaceThickening>(faces, thickness);
  return op;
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

Edge Edge::from_cubics(const double *controls, const double *spans, size_t count) {
  const int pieces = static_cast<int>(count);
  NCollection_Array1<gp_Pnt> poles(1, 3 * pieces + 1);
  for (int i = 0; i <= 3 * pieces; ++i) {
    poles.SetValue(i + 1, gp_Pnt(controls[3 * i], controls[3 * i + 1], controls[3 * i + 2]));
  }
  NCollection_Array1<double> knots(1, pieces + 1);
  NCollection_Array1<int> multiplicities(1, pieces + 1);
  knots.SetValue(1, 0.0);
  multiplicities.Init(3);
  multiplicities.SetValue(1, 4);
  multiplicities.SetValue(pieces + 1, 4);
  for (int i = 1; i <= pieces; ++i) {
    knots.SetValue(i + 1, knots.Value(i) + spans[i - 1]);
  }
  Handle(Geom_BSplineCurve) curve = new Geom_BSplineCurve(poles, knots, multiplicities, 3);
  // The kernel takes a curve for as smooth as its knots say, and a side face for as smooth as its curve.
  const double exact = 1e-9;
  for (int i = pieces; i > 1; --i) {
    if (!curve->RemoveKnot(i, 1, exact)) {
      curve->RemoveKnot(i, 2, exact);
    }
  }
  BRepBuilderAPI_MakeEdge maker(curve);
  return edge_of(maker);
}

Edge Edge::from_ellipse(const double *places, double from, double to) {
  const auto place = [&](int i) { return gp_Pnt(places[3 * i], places[3 * i + 1], places[3 * i + 2]); };
  const gp_Pnt center = place(0);
  gp_Vec x(center, place(1)), y(center, place(2));
  // The kernel takes the longer axis first.
  if (y.Magnitude() > x.Magnitude()) {
    const gp_Vec first = x;
    x = y;
    y = first.Reversed();
    from -= M_PI_2;
    to -= M_PI_2;
  }
  if (y.Magnitude() <= gp::Resolution()) {
    throw Standard_ConstructionError("Geom_Ellipse got an axis without length");
  }
  const gp_Ax2 axes(center, gp_Dir(x.Crossed(y)), gp_Dir(x));
  Handle(Geom_Ellipse) curve = new Geom_Ellipse(axes, x.Magnitude(), y.Magnitude());
  BRepBuilderAPI_MakeEdge maker(curve, from, to);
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

double Edge::settled_length() const {
  if (!BRep_Tool::IsGeometric(edge)) {
    return length();
  }
  const BRepAdaptor_Curve curve(edge);
  const int order = 10;
  math_Vector points(1, order), weights(1, order);
  math::GaussPoints(order, points);
  math::GaussWeights(order, weights);
  const auto sum = [&](double from, double to) {
    const double middle = 0.5 * (from + to), reach = 0.5 * (to - from);
    double total = 0.0;
    for (int i = 1; i <= order; ++i) {
      gp_Pnt at;
      gp_Vec speed;
      curve.D1(middle + reach * points(i), at, speed);
      total += weights(i) * speed.Magnitude();
    }
    return total * reach;
  };
  // Halves a stretch until its halves add up to what it gave as a whole.
  const std::function<double(double, double, double, int)> settle = [&](double from, double to,
                                                                        double whole, int left) {
    const double middle = 0.5 * (from + to);
    const double first = sum(from, middle), second = sum(middle, to);
    const double halves = first + second;
    // Also ends where the sums are no numbers, as on an edge without an end.
    if (left == 0 || !(std::abs(halves - whole) > 1e-9 + 1e-12 * halves)) {
      return halves;
    }
    return settle(from, middle, first, left - 1) + settle(middle, to, second, left - 1);
  };
  const int count = curve.NbIntervals(GeomAbs_CN);
  NCollection_Array1<double> bounds(1, count + 1);
  curve.Intervals(bounds, GeomAbs_CN);
  std::vector<double> ends(bounds.begin(), bounds.end());
  // A flat ellipse turns sharply where it meets its long axis, which the sums over a stretch can
  // miss, so it is cut at its axes. The sharp turn of the others is at 0.
  const GeomAbs_CurveType type = curve.GetType();
  if (type == GeomAbs_Ellipse) {
    const double quarter = 0.5 * M_PI;
    for (double at = std::ceil(ends.front() / quarter); at * quarter < bounds.Last(); ++at) {
      ends.push_back(at * quarter);
    }
  } else if (type == GeomAbs_Parabola || type == GeomAbs_Hyperbola) {
    ends.push_back(std::clamp(0.0, bounds.First(), bounds.Last()));
  }
  std::sort(ends.begin(), ends.end());
  // A curve of one stretch starts in quarters, since the halves of an even one can be alike.
  const int parts = ends.size() == 2 ? 4 : 1;
  double total = 0.0;
  for (std::size_t i = 1; i < ends.size(); ++i) {
    const double step = (ends[i] - ends[i - 1]) / parts;
    for (int part = 0; part < parts; ++part) {
      const double from = ends[i - 1] + part * step;
      total += settle(from, from + step, sum(from, from + step), 30);
    }
  }
  return total;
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

bool Edge::ellipse_axes(double *places) const {
  double first, last;
  if (BRep_Tool::Curve(edge, first, last).IsNull()) {
    return false;
  }
  const BRepAdaptor_Curve curve(edge);
  gp_Pnt center;
  gp_Vec x, y;
  if (curve.GetType() == GeomAbs_Circle) {
    const gp_Circ circle = curve.Circle();
    center = circle.Location();
    x = gp_Vec(circle.XAxis().Direction()) * circle.Radius();
    y = gp_Vec(circle.YAxis().Direction()) * circle.Radius();
  } else if (curve.GetType() == GeomAbs_Ellipse) {
    const gp_Elips ellipse = curve.Ellipse();
    center = ellipse.Location();
    x = gp_Vec(ellipse.XAxis().Direction()) * ellipse.MajorRadius();
    y = gp_Vec(ellipse.YAxis().Direction()) * ellipse.MinorRadius();
  } else {
    return false;
  }
  const gp_Pnt at[] = {center, center.Translated(x), center.Translated(y)};
  for (int i = 0; i < 3; ++i) {
    places[3 * i] = at[i].X();
    places[3 * i + 1] = at[i].Y();
    places[3 * i + 2] = at[i].Z();
  }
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

namespace {
// Splits a curve into cubic pieces that share its points and directions at their ends.
struct CubicPieces {
  const BRepAdaptor_Curve &curve;
  double gap;
  // Where the curve turns a corner, its direction is read just beside.
  std::vector<double> corners;
  std::vector<double> out;

  gp_Vec direction(double at, double toward) const {
    for (const double corner : corners) {
      if (std::abs(corner - at) < 1e-12 * (1.0 + std::abs(at))) {
        at += 1e-9 * (toward - at);
        break;
      }
    }
    gp_Pnt point;
    gp_Vec speed;
    curve.D1(at, point, speed);
    return speed;
  }

  void add(double from, double to, int halvings) {
    const double span = to - from;
    const gp_XYZ a = curve.Value(from).XYZ(), d = curve.Value(to).XYZ();
    const gp_XYZ b = a + direction(from, to).XYZ() * (span / 3.0);
    const gp_XYZ c = d - direction(to, from).XYZ() * (span / 3.0);
    bool close = true;
    // Uneven places, so a curve that repeats itself can't agree at all of them by chance.
    for (const double t : {0.17, 0.39, 0.58, 0.83}) {
      const double s = 1.0 - t;
      const gp_XYZ at = a * (s * s * s) + b * (3.0 * s * s * t) + c * (3.0 * s * t * t) + d * (t * t * t);
      close = close && (at - curve.Value(from + span * t).XYZ()).Modulus() <= gap;
    }
    if (!close && halvings > 0) {
      const double middle = from + 0.5 * span;
      add(from, middle, halvings - 1);
      add(middle, to, halvings - 1);
      return;
    }
    for (const gp_XYZ &control : {a, b, c, d}) {
      out.insert(out.end(), {control.X(), control.Y(), control.Z()});
    }
    out.push_back(span);
  }
};
} // namespace

std::vector<double> Edge::cubics(double gap) const {
  if (BRep_Tool::Degenerated(edge)) {
    return {};
  }
  const BRepAdaptor_Curve curve(edge);
  if (Precision::IsInfinite(curve.FirstParameter()) || Precision::IsInfinite(curve.LastParameter())) {
    return {};
  }
  const auto breaks = [&](GeomAbs_Shape smooth) {
    NCollection_Array1<double> at(1, curve.NbIntervals(smooth) + 1);
    curve.Intervals(at, smooth);
    return std::vector<double>(at.begin(), at.end());
  };
  std::vector<double> corners = breaks(GeomAbs_C1);
  corners.erase(corners.begin());
  corners.pop_back();
  CubicPieces pieces{curve, gap, corners, {}};
  // Between two breaks the curve is one polynomial, which a cubic one meets exactly.
  const std::vector<double> smooth = breaks(GeomAbs_CN);
  for (std::size_t i = 0; i + 1 < smooth.size(); ++i) {
    pieces.add(smooth[i], smooth[i + 1], 14);
  }
  return pieces.out;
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

bool Edge::curve_ends(double *out) const {
  if (edge.IsNull() || BRep_Tool::Degenerated(edge)) {
    return false;
  }
  TopoDS_Vertex vertices[2];
  TopExp::Vertices(edge, vertices[0], vertices[1]);
  if (vertices[0].IsNull() || vertices[1].IsNull()) {
    return false;
  }
  const BRepAdaptor_Curve curve(edge);
  const double parameters[2] = {curve.FirstParameter(), curve.LastParameter()};
  for (size_t i = 0; i < 2; ++i, out += 7) {
    gp_Pnt on_curve;
    gp_Vec tangent;
    curve.D1(parameters[i], on_curve, tangent);
    if (tangent.Magnitude() < Precision::Confusion()) {
      return false;
    }
    tangent.Normalize();
    const gp_Pnt point = BRep_Tool::Pnt(vertices[i]);
    const double values[7] = {point.X(),   point.Y(),   point.Z(),  tangent.X(),
                              tangent.Y(), tangent.Z(), BRep_Tool::Tolerance(vertices[i])};
    std::copy(values, values + 7, out);
  }
  return true;
}

bool Edge::part(double from, double to, Edge &out) const {
  if (edge.IsNull() || BRep_Tool::Degenerated(edge)) {
    return false;
  }
  double first, last;
  Handle(Geom_Curve) curve = BRep_Tool::Curve(edge, first, last);
  if (curve.IsNull()) {
    return false;
  }
  if (const auto trimmed = Handle(Geom_TrimmedCurve)::DownCast(curve)) {
    curve = trimmed->BasisCurve();
  }
  const GeomAdaptor_Curve adaptor(curve);
  const double length = GCPnts_AbscissaPoint::Length(adaptor, first, last);
  const double tolerance = Precision::Confusion();
  if (to - from <= tolerance || to - from > length + tolerance ||
      ((from < -tolerance || to > length + tolerance) && !curve->IsPeriodic())) {
    return false;
  }
  TopoDS_Vertex ends[2];
  TopExp::Vertices(edge, ends[0], ends[1]);
  TopoDS_Vertex vertices[2];
  double parameters[2];
  const double at[2] = {from, to};
  for (int i = 0; i < 2; ++i) {
    if (std::abs(at[i]) <= tolerance) {
      parameters[i] = first;
      vertices[i] = ends[0];
    } else if (std::abs(at[i] - length) <= tolerance) {
      parameters[i] = last;
      vertices[i] = ends[1];
    } else {
      const GCPnts_AbscissaPoint point(adaptor, at[i], first);
      if (!point.IsDone()) {
        return false;
      }
      parameters[i] = point.Parameter();
    }
    if (vertices[i].IsNull()) {
      vertices[i] = BRepBuilderAPI_MakeVertex(curve->Value(parameters[i]));
    }
  }
  // Each vertex once per edge, or the stretch counts as closed.
  BRepBuilderAPI_MakeEdge maker(curve, TopoDS::Vertex(vertices[0].Oriented(TopAbs_FORWARD)),
                                TopoDS::Vertex(vertices[1].Oriented(TopAbs_REVERSED)),
                                parameters[0], parameters[1]);
  if (!maker.IsDone()) {
    return false;
  }
  out.edge = TopoDS::Edge(maker.Edge().Oriented(edge.Orientation()));
  return true;
}

std::vector<double> Edge::crossings(const geom::Point &origin,
                                    const geom::Direction &normal) const {
  std::vector<double> lengths;
  double first, last;
  if (edge.IsNull() || BRep_Tool::Degenerated(edge)) {
    return lengths;
  }
  const Handle(Geom_Curve) curve = BRep_Tool::Curve(edge, first, last);
  if (curve.IsNull()) {
    return lengths;
  }
  const Handle(Geom_TrimmedCurve) trimmed = new Geom_TrimmedCurve(curve, first, last);
  GeomAPI_IntCS crossing(trimmed, new Geom_Plane(origin.point, normal.direction));
  if (!crossing.IsDone()) {
    return lengths;
  }
  const GeomAdaptor_Curve adaptor(curve, first, last);
  for (int i = 1; i <= crossing.NbPoints(); ++i) {
    double u, v, w;
    crossing.Parameters(i, u, v, w);
    if (w > first && w < last) {
      lengths.push_back(GCPnts_AbscissaPoint::Length(adaptor, first, w));
    } else {
      lengths.push_back(w <= first ? 0.0 : GCPnts_AbscissaPoint::Length(adaptor, first, last));
    }
  }
  std::sort(lengths.begin(), lengths.end());
  return lengths;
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

size_t Face::triangle_count() const {
  TopLoc_Location location;
  const Handle(Poly_Triangulation) &mesh = BRep_Tool::Triangulation(face, location);
  return mesh.IsNull() ? 0 : static_cast<size_t>(mesh->NbTriangles());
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

namespace {
// The point of `face` in the middle of its parameters and the outward normal there.
void middle_normal(const TopoDS_Face &face, const BRepAdaptor_Surface &surface,
                   gp_Pnt &point, gp_Vec &normal) {
  gp_Vec du, dv;
  surface.D1((surface.FirstUParameter() + surface.LastUParameter()) / 2.0,
             (surface.FirstVParameter() + surface.LastVParameter()) / 2.0,
             point, du, dv);
  normal = du.Crossed(dv);
  if (face.Orientation() == TopAbs_REVERSED) {
    normal.Reverse();
  }
}
} // namespace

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
  gp_Vec normal;
  middle_normal(face, surface, point, normal);
  const gp_Vec offset(axis.Location(), point);
  const gp_Vec radial = offset - along * offset.Dot(along);
  out[6] = normal.Dot(radial) > 0.0 ? 1.0 : 0.0;
  return true;
}

bool Face::whole_surface(const Shape &around, Face &whole) const {
  Bnd_Box box;
  BRepBndLib::Add(around.shape, box, true);
  if (box.IsVoid()) {
    return false;
  }
  const double margin = 0.1 * std::sqrt(box.SquareExtent()) + 1.0;
  double low[3], high[3];
  box.Get(low[0], low[1], low[2], high[0], high[1], high[2]);
  const BRepAdaptor_Surface surface(face);
  double first[2] = {surface.FirstUParameter(), surface.FirstVParameter()};
  double last[2] = {surface.LastUParameter(), surface.LastVParameter()};
  // Widens the bounds past every corner of the box, `along` giving a corner's
  // parameters.
  const auto reach = [&](auto along, int from) {
    for (int corner = 0; corner < 8; ++corner) {
      const gp_Pnt point((corner & 1) ? high[0] : low[0],
                         (corner & 2) ? high[1] : low[1],
                         (corner & 4) ? high[2] : low[2]);
      double at[2] = {0.0, 0.0};
      along(point, at);
      for (int i = from; i < 2; ++i) {
        first[i] = std::min(first[i], at[i] - margin);
        last[i] = std::max(last[i], at[i] + margin);
      }
    }
  };
  BRepBuilderAPI_MakeFace make;
  switch (surface.GetType()) {
  case GeomAbs_Plane: {
    const gp_Pln plane = surface.Plane();
    reach(
        [&](const gp_Pnt &p, double *at) {
          ElSLib::Parameters(plane, p, at[0], at[1]);
        },
        0);
    make = BRepBuilderAPI_MakeFace(plane, first[0], last[0], first[1], last[1]);
    break;
  }
  case GeomAbs_Cylinder: {
    const gp_Cylinder cylinder = surface.Cylinder();
    reach(
        [&](const gp_Pnt &p, double *at) {
          ElSLib::Parameters(cylinder, p, at[0], at[1]);
        },
        1);
    make =
        BRepBuilderAPI_MakeFace(cylinder, 0.0, 2.0 * M_PI, first[1], last[1]);
    break;
  }
  case GeomAbs_Cone: {
    const gp_Cone cone = surface.Cone();
    const double apex = -cone.RefRadius() / std::sin(cone.SemiAngle());
    const bool above = (first[1] + last[1]) / 2.0 > apex;
    const gp_Ax3 position = cone.Position();
    const double slant = 1.0 / std::cos(cone.SemiAngle());
    const gp_Vec up(position.Direction());
    reach(
        [&](const gp_Pnt &p, double *at) {
          at[1] = gp_Vec(position.Location(), p).Dot(up) * slant;
        },
        1);
    // Past its apex a cone turns inside out, so the face's own side ends there.
    make = BRepBuilderAPI_MakeFace(cone, 0.0, 2.0 * M_PI,
                                   above ? apex : first[1],
                                   above ? last[1] : apex);
    break;
  }
  case GeomAbs_Sphere:
    make = BRepBuilderAPI_MakeFace(surface.Sphere(), 0.0, 2.0 * M_PI, -M_PI_2,
                                   M_PI_2);
    break;
  case GeomAbs_Torus:
    make = BRepBuilderAPI_MakeFace(surface.Torus(), 0.0, 2.0 * M_PI, 0.0,
                                   2.0 * M_PI);
    break;
  default:
    whole = *this;
    return true;
  }
  if (!make.IsDone()) {
    throw StdFail_NotDone("The surface makes no face");
  }
  whole = Face{TopoDS::Face(make.Face().Oriented(face.Orientation()))};
  return true;
}

bool Face::sphere_axes(double *out) const {
  const BRepAdaptor_Surface surface(face);
  if (surface.GetType() != GeomAbs_Sphere) {
    return false;
  }
  const gp_Ax3 position = surface.Sphere().Position();
  const gp_Pnt center = position.Location();
  out[0] = center.X();
  out[1] = center.Y();
  out[2] = center.Z();
  put_direction(out + 3, position.Direction());
  put_direction(out + 6, position.XDirection());
  gp_Pnt point;
  gp_Vec normal;
  middle_normal(face, surface, point, normal);
  out[9] = normal.Dot(gp_Vec(center, point)) > 0.0 ? 1.0 : 0.0;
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

double Face::tightest_radius(bool outward) const {
  constexpr int steps = 24;
  const BRepAdaptor_Surface surface(face);
  BRepLProp_SLProps props(surface, 2, Precision::Confusion());
  // The kernel counts a bend around a center on the normal's side as positive.
  const double side = outward == (face.Orientation() == TopAbs_REVERSED) ? -1.0 : 1.0;
  double bend = 0.0;
  const auto measure = [&](double u, double v) {
    props.SetParameters(u, v);
    if (props.IsCurvatureDefined()) {
      bend = std::max({bend, side * props.MinCurvature(), side * props.MaxCurvature()});
    }
  };
  double u0, u1, v0, v1;
  BRepTools::UVBounds(face, u0, u1, v0, v1);
  BRepTopAdaptor_FClass2d inside(face, Precision::PConfusion());
  for (int i = 0; i <= steps; ++i) {
    for (int j = 0; j <= steps; ++j) {
      const gp_Pnt2d at(u0 + (u1 - u0) * i / steps, v0 + (v1 - v0) * j / steps);
      if (inside.Perform(at) != TopAbs_OUT) {
        measure(at.X(), at.Y());
      }
    }
  }
  for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
    const TopoDS_Edge &edge = TopoDS::Edge(it.Current());
    double first, last;
    // The adaptor stays empty for an edge without a curve on the face and crashes when asked for a point.
    if (BRep_Tool::CurveOnSurface(edge, face, first, last).IsNull()) {
      continue;
    }
    const BRepAdaptor_Curve2d curve(edge, face);
    for (int i = 0; i <= steps; ++i) {
      const gp_Pnt2d at = curve.Value(first + (last - first) * i / steps);
      measure(at.X(), at.Y());
    }
  }
  return bend > 1e-9 ? 1.0 / bend : 0.0;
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

std::vector<double> Face::edge_curve_points(const Edge &edge, std::size_t per) const {
  std::vector<double> out;
  TopLoc_Location loc;
  const Handle(Poly_Triangulation) triangulation = BRep_Tool::Triangulation(face, loc);
  const Handle(Poly_PolygonOnTriangulation) polygon = BRep_Tool::PolygonOnTriangulation(edge.edge, triangulation, loc);
  if (polygon.IsNull() || !polygon->HasParameters() || per == 0) {
    return out;
  }
  const BRepAdaptor_Curve curve(edge.edge);
  const auto put = [&](double at) {
    const gp_Pnt p = curve.Value(at);
    out.insert(out.end(), {p.X(), p.Y(), p.Z()});
  };
  const int count = polygon->NbNodes();
  for (int i = 1; i < count; ++i) {
    const double from = polygon->Parameter(i);
    const double step = (polygon->Parameter(i + 1) - from) / static_cast<double>(per);
    for (std::size_t k = 0; k < per; ++k) {
      put(from + step * static_cast<double>(k));
    }
  }
  put(polygon->Parameter(count));
  return out;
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

void Loft::add_wire(const Wire &wire) {
  loft.AddWire(wire.wire);
  sections.Append(wire.wire);
}

void Loft::add_vertex(const Vertex &vertex) {
  loft.AddVertex(vertex.vertex);
  sections.Append(vertex.vertex);
}

void Loft::ensure_wire_compatibility(bool check) {
  loft.CheckCompatibility(check);
  compatible = check;
}

void Loft::follow_turns(bool follow) { along_turns = follow; }

// Matches the wires here where the kernel would get it wrong: past sections that face far apart, and
// beside a point, which it counts as a section of one edge, so it would cut the wires by angle.
void Loft::match_wires() {
  std::vector<TopoDS_Wire> wires;
  for (const TopoDS_Shape &section : sections) {
    if (section.ShapeType() == TopAbs_WIRE) {
      wires.push_back(TopoDS::Wire(section));
    }
  }
  const bool beside_point = static_cast<int>(wires.size()) < sections.Length();
  if (!compatible || wires.size() < 2 || (!beside_point && !along_turns)) {
    return;
  }
  // The kernel checks this too, but only after the match.
  for (const TopoDS_Wire &wire : wires) {
    for (TopExp_Explorer edges(wire, TopAbs_EDGE); edges.More(); edges.Next()) {
      const TopoDS_Edge &edge = TopoDS::Edge(edges.Current());
      double from = 0.0;
      double to = 0.0;
      BRep_Tool::Range(edge, from, to);
      TopoDS_Vertex start, end;
      TopExp::Vertices(edge, start, end);
      if (start.IsNull() || end.IsNull() || !std::isfinite(from) || !std::isfinite(to) ||
          Precision::IsInfinite(from) || Precision::IsInfinite(to)) {
        throw StdFail_NotDone("a section of the loft has an edge without two ends");
      }
    }
  }
  const bool unroll = along_turns && SectionMatch::needs_unrolling(wires);
  if (!unroll && !beside_point) {
    return;
  }
  const SectionMatch match =
      unroll ? SectionMatch::along_the_turn(wires, false) : SectionMatch::where_they_lie(wires);
  BRepOffsetAPI_ThruSections joined(true);
  joined.CheckCompatibility(false);
  size_t next = 0;
  for (const TopoDS_Shape &section : sections) {
    if (section.ShapeType() == TopAbs_VERTEX) {
      joined.AddVertex(TopoDS::Vertex(section));
      continue;
    }
    // Generated counts the edges as they are stored, the faces follow them around the wire.
    BRep_Builder builder;
    TopoDS_Wire ordered;
    builder.MakeWire(ordered);
    for (const TopoDS_Edge &edge : match.edges[next++]) {
      builder.Add(ordered, edge);
    }
    ordered.Closed(true);
    joined.AddWire(ordered);
  }
  loft = joined;
  matched = match.pieces;
}

Shape Loft::build() {
  // BRepOffsetAPI_ThruSections reads past its sections for fewer than two.
  if (sections.Length() < 2) {
    throw StdFail_NotDone("BRepOffsetAPI_ThruSections needs at least two sections");
  }
  match_wires();
  return built_shape(loft);
}

ShapeList Loft::generated(const Shape &sub) const {
  const NCollection_List<TopoDS_Shape> *edges = matched.Seek(sub.shape);
  if (!edges) {
    return shape::generated(&loft, sub);
  }
  ShapeList list;
  for (const TopoDS_Shape &edge : *edges) {
    for (Shape &face : shape::generated(&loft, Shape{edge}).shapes) {
      list.shapes.push_back(std::move(face));
    }
  }
  return list;
}

Shape Loft::first_shape() const {
  return Shape{const_cast<BRepOffsetAPI_ThruSections &>(loft).FirstShape()};
}

Shape Loft::last_shape() const {
  return Shape{const_cast<BRepOffsetAPI_ThruSections &>(loft).LastShape()};
}

// Planar solids

namespace {

// The straight edges between the corners of a planar solid, each made once.
class CornerEdges {
public:
  CornerEdges(const std::vector<gp_Pnt> &corners,
              const std::vector<double> &tolerances)
      : corners(corners), tolerances(tolerances) {
    for (std::size_t i = 0; i < corners.size(); ++i) {
      TopoDS_Vertex vertex;
      builder.MakeVertex(vertex, corners[i], tolerances.at(i));
      vertices.push_back(vertex);
    }
  }

  // The edge from corner `a` to `b`, reversed when it was made from `b` to `a`.
  TopoDS_Shape between(std::uint32_t a, std::uint32_t b) {
    const auto low = std::min(a, b);
    const auto high = std::max(a, b);
    auto [found, added] = edges.try_emplace((std::uint64_t{low} << 32) | high);
    TopoDS_Edge &edge = found->second;
    if (added) {
      const gp_Vec along(corners.at(low), corners.at(high));
      builder.MakeEdge(edge, new Geom_Line(corners[low], gp_Dir(along)),
                       std::max(tolerances[low], tolerances[high]));
      builder.Add(edge, vertices[low].Oriented(TopAbs_FORWARD));
      builder.Add(edge, vertices[high].Oriented(TopAbs_REVERSED));
      builder.Range(edge, 0.0, along.Magnitude());
    }
    return edge.Oriented(a == low ? TopAbs_FORWARD : TopAbs_REVERSED);
  }

private:
  const std::vector<gp_Pnt> &corners;
  const std::vector<double> &tolerances;
  std::vector<TopoDS_Vertex> vertices;
  std::unordered_map<std::uint64_t, TopoDS_Edge> edges;
  BRep_Builder builder;
};

} // namespace

Shape Shape::planar_solid(const std::vector<gp_Pnt> &corners,
                          const std::vector<double> &tolerances,
                          const std::vector<gp_Pln> &planes,
                          const std::vector<std::uint32_t> &loops,
                          const std::vector<std::uint32_t> &shells) {
  CornerEdges edges(corners, tolerances);
  BRep_Builder builder;
  TopoDS_Solid solid;
  builder.MakeSolid(solid);
  std::size_t at = 0;
  std::size_t face_index = 0;
  for (const auto face_count : shells) {
    TopoDS_Shell shell;
    builder.MakeShell(shell);
    for (std::uint32_t f = 0; f < face_count; ++f) {
      TopoDS_Face face;
      builder.MakeFace(face, new Geom_Plane(planes.at(face_index++)),
                       Precision::Confusion());
      const auto loop_count = loops.at(at++);
      for (std::uint32_t l = 0; l < loop_count; ++l) {
        TopoDS_Wire wire;
        builder.MakeWire(wire);
        const auto count = loops.at(at++);
        for (std::uint32_t i = 0; i < count; ++i) {
          builder.Add(wire, edges.between(loops.at(at + i),
                                          loops.at(at + (i + 1) % count)));
        }
        at += count;
        wire.Closed(true);
        builder.Add(face, wire);
      }
      builder.Add(shell, face);
    }
    shell.Closed(true);
    builder.Add(solid, shell);
  }
  return Shape{solid};
}

// SameDomainUnion

// Fills the copy of `sub`'s own data with what `EmptyCopied` leaves out: flags and triangulations.
static void complete_copy(const TopoDS_Shape &sub, TopoDS_Shape &copy) {
  copy.Checked(sub.Checked());
  copy.Orientable(sub.Orientable());
  copy.Closed(sub.Closed());
  copy.Infinite(sub.Infinite());
  copy.Convex(sub.Convex());
  if (sub.ShapeType() == TopAbs_FACE) {
    const auto from = occ::down_cast<BRep_TFace>(sub.TShape());
    const auto to = occ::down_cast<BRep_TFace>(copy.TShape());
    to->NaturalRestriction(from->NaturalRestriction());
    to->Triangulations(from->Triangulations(), from->ActiveTriangulation());
  } else if (sub.ShapeType() == TopAbs_EDGE) {
    auto &curves = occ::down_cast<BRep_TEdge>(copy.TShape())->ChangeCurves();
    curves.Clear();
    for (const auto &curve : occ::down_cast<BRep_TEdge>(sub.TShape())->Curves()) {
      curves.Append(curve->Copy());
    }
  } else if (sub.ShapeType() == TopAbs_VERTEX) {
    occ::down_cast<BRep_TVertex>(copy.TShape())->ChangePoints() = occ::down_cast<BRep_TVertex>(sub.TShape())->Points();
  }
}

// Gives the new `copy` of a face, edge or corner what `EmptyCopied` copies of `sub`.
static void fill_copy(const TopoDS_Shape &sub, const TopoDS_Shape &copy) {
  if (sub.ShapeType() == TopAbs_FACE) {
    const auto from = occ::down_cast<BRep_TFace>(sub.TShape());
    const auto to = occ::down_cast<BRep_TFace>(copy.TShape());
    to->Surface(from->Surface());
    to->Location(from->Location());
    to->Tolerance(from->Tolerance());
  } else if (sub.ShapeType() == TopAbs_EDGE) {
    const auto from = occ::down_cast<BRep_TEdge>(sub.TShape());
    const auto to = occ::down_cast<BRep_TEdge>(copy.TShape());
    to->Tolerance(from->Tolerance());
    to->Degenerated(from->Degenerated());
    to->SameParameter(from->SameParameter());
    to->SameRange(from->SameRange());
  } else {
    const auto from = occ::down_cast<BRep_TVertex>(sub.TShape());
    const auto to = occ::down_cast<BRep_TVertex>(copy.TShape());
    to->Pnt(from->Pnt());
    to->Tolerance(from->Tolerance());
  }
}

TopoDS_Shape TopologyCopy::key(const TopoDS_Shape &sub) const {
  return (apart ? sub : sub.Located(TopLoc_Location())).Oriented(TopAbs_FORWARD);
}

void TopologyCopy::place(const TopoDS_Shape &sub, const occ::handle<TopoDS_TShape> &place) {
  places.Bind(key(sub), place);
}

TopoDS_Shape TopologyCopy::add(const TopoDS_Shape &shape) {
  const TopoDS_Shape own = key(shape);
  if (!copies.IsBound(own)) {
    TopoDS_Shape copy = own;
    if (const occ::handle<TopoDS_TShape> *place = places.Seek(own)) {
      copy.TShape(*place);
      fill_copy(own, copy);
    } else {
      copy.EmptyCopy();
    }
    for (TopoDS_Iterator it(own); it.More(); it.Next()) {
      BRep_Builder().Add(copy, add(it.Value()));
    }
    complete_copy(own, copy);
    copies.Bind(own, copy);
  }
  return copied(shape);
}

void TopologyCopy::undo(const TopologyCopy &other) {
  for (const auto &[original, copy] : other.copies.Items()) {
    copies.Bind(copy, original);
  }
}

TopoDS_Shape TopologyCopy::copied(const TopoDS_Shape &sub) const {
  const TopoDS_Shape *copy = copies.Seek(key(sub));
  return copy ? copy->Located(sub.Location()).Oriented(sub.Orientation()) : TopoDS_Shape();
}

// FaceVolumes

bool FaceVolumes::Side::operator==(const Side &side) const {
  return edge.IsEqual(side.edge) && curve == side.curve && other == side.other && first == side.first &&
         last == side.last;
}

std::vector<FaceVolumes::Side> FaceVolumes::sides_of(const TopoDS_Face &face) {
  TopLoc_Location location;
  const occ::handle<Geom_Surface> &surface = BRep_Tool::Surface(face, location);
  std::vector<Side> sides;
  for (BRepGProp_Domain domain(face); domain.More(); domain.Next()) {
    const TopoDS_Edge &edge = domain.Value();
    Side side{edge, nullptr, nullptr, 0.0, 0.0};
    const TopLoc_Location placed = location.Predivided(edge.Location());
    for (const auto &curve : occ::down_cast<BRep_TEdge>(edge.TShape())->Curves()) {
      const bool on_face = curve->IsCurveOnSurface(surface, placed);
      // Only an edge without a curve on its plane is measured along its curve in space.
      if (!on_face && !curve->IsCurve3D()) {
        continue;
      }
      if (on_face) {
        side.curve = curve->PCurve();
        side.other = curve->IsCurveOnClosedSurface() ? curve->PCurve2() : nullptr;
      } else {
        side.curve = curve->Curve3D();
      }
      if (const auto range = occ::down_cast<BRep_GCurve>(curve)) {
        range->Range(side.first, side.last);
      }
      if (on_face) {
        break;
      }
    }
    sides.push_back(std::move(side));
  }
  return sides;
}

bool FaceVolumes::measure(const TopoDS_Face &face, Share &share) {
  try {
    measure_face(face, share.origin, share.volume, share.area);
  } catch (const Standard_Failure &) {
    return false;
  }
  return std::isfinite(share.volume) && std::isfinite(share.area.SquareModulus());
}

const FaceVolumes::Share *FaceVolumes::share_of(const TopoDS_Face &face) {
  Share share{};
  share.surface = BRep_Tool::Surface(face, share.location);
  if (share.surface.IsNull() || face.NbChildren() == 0) {
    return nullptr;
  }
  share.sides = sides_of(face);
  // An operation of the kernel may give the edges of a face it keeps other curves. No call of `occara`
  // is known to give one that changes the volume, so no test covers this.
  if (const Share *known = shares.Seek(face); known && known->surface == share.surface &&
                                              known->location == share.location && known->sides == share.sides) {
    return known;
  }
  for (TopExp_Explorer ex(face, TopAbs_VERTEX); ex.More(); ex.Next()) {
    share.origin = BRep_Tool::Pnt(TopoDS::Vertex(ex.Current())).XYZ();
    share.vertices += share.origin;
    ++share.vertex_count;
  }
  if (!measure(face, share)) {
    return nullptr;
  }
  shares.Bind(face, share);
  return shares.Seek(face);
}

double FaceVolumes::volume(const TopoDS_Shape &shape) {
  std::vector<std::pair<const Share *, bool>> found;
  gp_XYZ center(0.0, 0.0, 0.0);
  int vertex_count = 0;
  for (TopExp_Explorer ex(shape, TopAbs_FACE); ex.More(); ex.Next()) {
    const TopoDS_Face &face = TopoDS::Face(ex.Current());
    const Share *share = share_of(face);
    if (!share) {
      return Shape{shape}.volume();
    }
    center += share->vertices;
    vertex_count += share->vertex_count;
    if (face.Orientation() == TopAbs_FORWARD || face.Orientation() == TopAbs_REVERSED) {
      found.emplace_back(share, face.Orientation() == TopAbs_REVERSED);
    }
  }
  if (vertex_count == 0) {
    return Shape{shape}.volume();
  }
  center /= vertex_count;
  double volume = 0.0, size = 0.0;
  for (const auto &[share, reversed] : found) {
    const double moved = (share->origin - center).Dot(share->area) / 3.0;
    volume += reversed ? -(share->volume + moved) : share->volume + moved;
    size += std::abs(share->volume) + std::abs(moved);
  }
  // Rounding decides the sign of so small a sum, so the kernel's own sum gives it.
  return std::abs(volume) <= 1e-12 * size ? Shape{shape}.volume() : volume;
}

// Whether every solid has volume and passes the kernel's checks, which can crash on one without.
static bool solids_are_valid(const TopoDS_Shape &shape, FaceVolumes &volumes) {
  for (TopExp_Explorer ex(shape, TopAbs_SOLID); ex.More(); ex.Next()) {
    if (!(volumes.volume(ex.Current()) > 0.0) || !BRepCheck_Analyzer(ex.Current()).IsValid()) {
      return false;
    }
  }
  return true;
}

// Puts `made`, the copy `copies` holds of a face, on a surface of its own with the curves of `face`.
// The edges only gain curves, so whatever else they bound stays as it was.
static void give_own_surface(const TopoDS_Face &face, const TopologyCopy &copies) {
  const TopoDS_Face forward = TopoDS::Face(face.Oriented(TopAbs_FORWARD));
  const TopoDS_Face made = TopoDS::Face(copies.copied(forward));
  const auto data = occ::down_cast<BRep_TFace>(made.TShape());
  data->Surface(occ::down_cast<Geom_Surface>(data->Surface()->Copy()));
  const BRep_Builder builder;
  for (TopExp_Explorer ex(forward, TopAbs_EDGE); ex.More(); ex.Next()) {
    const TopoDS_Edge from = TopoDS::Edge(ex.Current().Oriented(TopAbs_FORWARD));
    const TopoDS_Edge to = TopoDS::Edge(copies.copied(from));
    const double tolerance = BRep_Tool::Tolerance(from);
    builder.UpdateEdge(to, tolerance);
    for (TopoDS_Iterator it(from); it.More(); it.Next()) {
      const TopoDS_Vertex &vertex = TopoDS::Vertex(it.Value());
      builder.UpdateVertex(TopoDS::Vertex(copies.copied(vertex)), BRep_Tool::Tolerance(vertex));
    }
    double first = 0.0, last = 0.0;
    bool stored = false;
    const occ::handle<Geom2d_Curve> curve = BRep_Tool::CurveOnSurface(from, forward, first, last, &stored);
    if (!stored || curve.IsNull()) {
      continue;
    }
    if (BRep_Tool::IsClosed(from, forward)) {
      const occ::handle<Geom2d_Curve> other =
          BRep_Tool::CurveOnSurface(TopoDS::Edge(from.Reversed()), forward, first, last);
      builder.UpdateEdge(to, curve, other, made, tolerance);
    } else {
      builder.UpdateEdge(to, curve, made, tolerance);
    }
    builder.Range(to, made, first, last);
  }
}

// Keeps how smoothly the `made` faces of `shape` meet others at its edges in what `copies` made of them.
static void keep_continuity(const TopoDS_Shape &shape, const TopologyCopy &copies,
                            const NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> &made) {
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> owners;
  TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, owners);
  for (const auto &[edge, faces] : owners.Items()) {
    if (faces.Extent() != 2) {
      continue;
    }
    const TopoDS_Face &one = TopoDS::Face(faces.First());
    const TopoDS_Face &other = TopoDS::Face(faces.Last());
    if (!made.Contains(one) && !made.Contains(other)) {
      continue;
    }
    const GeomAbs_Shape continuity = BRep_Tool::Continuity(TopoDS::Edge(edge), one, other);
    if (continuity != GeomAbs_C0) {
      BRep_Builder().Continuity(TopoDS::Edge(copies.copied(edge)), TopoDS::Face(copies.copied(one)),
                                TopoDS::Face(copies.copied(other)), continuity);
    }
  }
}

SameDomainUnion::Shared::State SameDomainUnion::Shared::state_of(const TopoDS_Shape &sub) {
  State state{0.0, {}, sub.Modified(), sub.Checked()};
  if (sub.ShapeType() == TopAbs_EDGE) {
    state.tolerance = BRep_Tool::Tolerance(TopoDS::Edge(sub));
    state.curves = occ::down_cast<BRep_TEdge>(sub.TShape())->Curves();
  } else {
    state.tolerance = BRep_Tool::Tolerance(TopoDS::Vertex(sub));
  }
  return state;
}

void SameDomainUnion::Shared::put(const State &state) const {
  if (sub.ShapeType() == TopAbs_EDGE) {
    const auto edge = occ::down_cast<BRep_TEdge>(sub.TShape());
    edge->Tolerance(state.tolerance);
    edge->ChangeCurves() = state.curves;
  } else {
    occ::down_cast<BRep_TVertex>(sub.TShape())->Tolerance(state.tolerance);
  }
  sub.TShape()->Modified(state.modified);
  sub.TShape()->Checked(state.checked);
}

void SameDomainUnion::put(bool merged) const {
  for (const Shared &own : shared) {
    own.put(merged ? own.merged : own.before);
  }
}

SameDomainUnion SameDomainUnion::create(const Shape &shape) {
  // The merge writes curves on the surface of a group's first face into the group's edges, and leaves
  // them there when it can't build the merged face. The shape shares its edges with others, so the merge
  // gets a copy, and only the faces and edges it made leave it. `put` takes back what those need of the
  // edges it kept.
  auto copy = std::make_shared<TopologyCopy>();
  const TopoDS_Shape input = copy->add(shape.shape);
  ShapeUpgrade_UnifySameDomain unify(input, true, true, false);
  unify.Build();
  if (unify.Shape().IsNull()) {
    throw StdFail_NotDone("ShapeUpgrade_UnifySameDomain gave no shape");
  }
  if (unify.Shape().IsSame(input)) {
    return SameDomainUnion{shape.shape, shape.shape, nullptr, nullptr, nullptr, {}};
  }
  auto back = std::make_shared<TopologyCopy>();
  back->undo(*copy);
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> faces;
  TopExp::MapShapes(unify.Shape(), TopAbs_FACE, faces);
  NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> made;
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> bounds;
  for (const TopoDS_Shape &face : faces) {
    if (back->copied(face).IsNull()) {
      made.Add(face);
      TopExp::MapShapes(face, TopAbs_EDGE, bounds);
      TopExp::MapShapes(face, TopAbs_VERTEX, bounds);
    }
  }
  std::vector<Shared> shared;
  for (const TopoDS_Shape &sub : bounds) {
    if (const TopoDS_Shape own = back->copied(sub); !own.IsNull()) {
      shared.push_back(Shared{own, Shared::state_of(own), {}});
    }
  }
  // Writing a curve or how smoothly faces meet can change the entry an edge holds.
  for (const Shared &own : shared) {
    if (own.sub.ShapeType() == TopAbs_EDGE) {
      auto &curves = occ::down_cast<BRep_TEdge>(own.sub.TShape())->ChangeCurves();
      curves.Clear();
      for (const auto &curve : own.before.curves) {
        curves.Append(curve->Copy());
      }
    }
  }
  const TopoDS_Shape result = back->add(unify.Shape());
  for (const TopoDS_Shape &face : faces) {
    if (made.Contains(face)) {
      give_own_surface(TopoDS::Face(face), *back);
    }
  }
  keep_continuity(unify.Shape(), *back, made);
  for (Shared &own : shared) {
    own.merged = Shared::state_of(own.sub);
  }
  return SameDomainUnion{shape.shape, result, std::move(copy), unify.History(), std::move(back), std::move(shared)};
}

bool SameDomainUnion::is_refused(FaceVolumes &volumes) const {
  return copy && !solids_are_valid(result, volumes) && solids_are_valid(input, volumes);
}

ShapeList SameDomainUnion::made(const NCollection_List<TopoDS_Shape> &merged) const {
  ShapeList list;
  for (const TopoDS_Shape &sub : merged) {
    if (const TopoDS_Shape own = back->copied(sub); !own.IsNull()) {
      list.shapes.push_back(Shape{own});
    }
  }
  return list;
}

ShapeList SameDomainUnion::modified(const Shape &sub) const {
  const TopoDS_Shape own = copy ? copy->copied(sub.shape) : TopoDS_Shape();
  return own.IsNull() ? ShapeList{} : made(history->Modified(own));
}

ShapeList SameDomainUnion::generated(const Shape &sub) const {
  const TopoDS_Shape own = copy ? copy->copied(sub.shape) : TopoDS_Shape();
  return own.IsNull() ? ShapeList{} : made(history->Generated(own));
}

bool SameDomainUnion::is_deleted(const Shape &sub) const {
  const TopoDS_Shape own = copy ? copy->copied(sub.shape) : TopoDS_Shape();
  return !own.IsNull() && history->IsRemoved(own);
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
