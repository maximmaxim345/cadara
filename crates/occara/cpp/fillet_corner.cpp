// Where two fillets end at one sharp corner, the kernel intersects their faces from that corner on.
// It lies on the seam of the cylinder that rounds a straight edge, so rounding decides whether the
// line starts at angle 0 or a whole turn on. In the second case the curve fitted through it winds
// around the cylinder within its first thousandths and the solid is broken there.
// Intersecting again with the seam turned to the far side gives the edge the kernel meant to make.
#include "fillet_corner.hpp"
#include <BRep_Builder.hxx>
#include <BRep_TEdge.hxx>
#include <BRep_TVertex.hxx>
#include <BRep_Tool.hxx>
#include <ChFi3d_Builder_0.hxx>
#include <Geom2d_Curve.hxx>
#include <GeomAdaptor_Curve.hxx>
#include <GeomAdaptor_Surface.hxx>
#include <Geom_Curve.hxx>
#include <Geom_Surface.hxx>
#include <NCollection_Array1.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <Precision.hxx>
#include <Standard_Failure.hxx>
#include <TopExp.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Vertex.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <optional>
#include <vector>

namespace occara::shape {

namespace {

using Around = NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher>;

constexpr double TURN = 2.0 * M_PI;
// The kernel builds fillets to this tolerance and their parameters to a tenth of it.
constexpr double FILLET_TOLERANCE = 1e-4;
constexpr double PARAMETER_TOLERANCE = 1e-5;
// The winding takes up two hundredths of the edge at its end.
constexpr int SAMPLES = 200;

// One of the two faces beside an edge, with the edge's curve on it.
struct Side {
  TopoDS_Face face;
  occ::handle<Geom_Surface> surface;
  occ::handle<Geom2d_Curve> on_surface;
};

struct Fitted {
  occ::handle<Geom_Curve> curve;
  std::array<Side, 2> sides;
  double first;
  double last;

  // The largest distance between the curve and its image on either face.
  double deviation() const {
    double most = 0.0;
    for (int i = 0; i <= SAMPLES; i++) {
      const double t = first + (last - first) * i / SAMPLES;
      const gp_Pnt point = curve->Value(t);
      for (const Side &side : sides) {
        const gp_Pnt2d uv = side.on_surface->Value(t);
        most = std::max(most, point.Distance(side.surface->Value(uv.X(), uv.Y())));
      }
    }
    return most;
  }
};

bool on_cylinder(const Side &side) {
  return GeomAdaptor_Surface(side.surface).GetType() == GeomAbs_Cylinder;
}

// Whether the curve goes around a cylinder more than once, or runs about a turn further than its middle does.
// Any other edge off its faces stays as the kernel made it: intersecting its faces again can take minutes and has no limit.
bool winds(const Fitted &edge) {
  constexpr int END = SAMPLES / 20;
  return std::any_of(edge.sides.begin(), edge.sides.end(), [&](const Side &side) {
    if (!on_cylinder(side)) {
      return false;
    }
    std::vector<double> angles;
    for (int i = 0; i <= SAMPLES; i++) {
      angles.push_back(side.on_surface->Value(edge.first + (edge.last - edge.first) * i / SAMPLES).X());
    }
    const auto [least, most] = std::minmax_element(angles.begin(), angles.end());
    const auto [inner_least, inner_most] = std::minmax_element(angles.begin() + END, angles.end() - END);
    const double span = *most - *least;
    return span > 1.01 * TURN || span - (*inner_most - *inner_least) > TURN / 2.0;
  });
}

// The curves of `edge` between two faces, empty for a curve no intersection had to fit.
std::optional<Fitted> fitted(const TopoDS_Edge &edge, const NCollection_List<TopoDS_Shape> &faces) {
  Fitted found;
  found.curve = BRep_Tool::Curve(edge, found.first, found.last);
  if (found.curve.IsNull() || faces.Extent() != 2 ||
      GeomAdaptor_Curve(found.curve).GetType() < GeomAbs_BezierCurve) {
    return std::nullopt;
  }
  auto side = found.sides.begin();
  for (const TopoDS_Shape &face : faces) {
    side->face = TopoDS::Face(face);
    side->surface = BRep_Tool::Surface(side->face);
    double first = 0.0;
    double last = 0.0;
    side->on_surface = BRep_Tool::CurveOnSurface(edge, side->face, first, last);
    if (side->on_surface.IsNull() || first != found.first || last != found.last) {
      return std::nullopt;
    }
    side++;
  }
  return found;
}

// Intersects the faces of `wound` again between its ends, empty when that gives no better edge.
std::optional<Fitted> intersected_again(const Fitted &wound) {
  std::array<occ::handle<GeomAdaptor_Surface>, 2> surfaces;
  std::array<double, 2> turned{};
  NCollection_Array1<double> from(1, 4);
  NCollection_Array1<double> to(1, 4);
  for (int i = 0; i < 2; i++) {
    const Side &side = wound.sides[i];
    const gp_Pnt2d start = side.on_surface->Value(wound.first);
    gp_Pnt2d end = side.on_surface->Value(wound.last);
    surfaces[i] = new GeomAdaptor_Surface(side.surface);
    if (on_cylinder(side)) {
      const gp_Cylinder cylinder = surfaces[i]->Cylinder();
      end.SetX(end.X() - TURN * std::round((end.X() - start.X()) / TURN));
      turned[i] = (start.X() + end.X()) / 2.0 - M_PI;
      const double angle = cylinder.Position().Direct() ? turned[i] : -turned[i];
      const auto away = occ::down_cast<Geom_Surface>(side.surface->Rotated(cylinder.Axis(), angle));
      const auto [u_min, u_max] = std::minmax({start.X() - turned[i], end.X() - turned[i]});
      const auto [v_min, v_max] = std::minmax({start.Y(), end.Y()});
      const double room = 4.0 * cylinder.Radius();
      surfaces[i] = new GeomAdaptor_Surface(away, u_min, u_max, v_min - room, v_max + room);
    }
    from(2 * i + 1) = start.X() - turned[i];
    from(2 * i + 2) = start.Y();
    to(2 * i + 1) = end.X() - turned[i];
    to(2 * i + 2) = end.Y();
  }
  Fitted again = wound;
  double reached = 0.0;
  try {
    if (!ChFi3d_ComputeCurves(surfaces[0], surfaces[1], from, to, again.curve,
                              again.sides[0].on_surface, again.sides[1].on_surface,
                              FILLET_TOLERANCE, PARAMETER_TOLERANCE, reached)) {
      return std::nullopt;
    }
  } catch (const Standard_Failure &) {
    return std::nullopt;
  }
  for (int i = 0; i < 2; i++) {
    again.sides[i].on_surface->Translate(gp_Vec2d(turned[i], 0.0));
  }
  again.first = again.curve->FirstParameter();
  again.last = again.curve->LastParameter();
  const auto same = [](const gp_Pnt &a, const gp_Pnt &b) { return a.Distance(b) < FILLET_TOLERANCE; };
  if (!same(again.curve->Value(again.first), wound.curve->Value(wound.first)) ||
      !same(again.curve->Value(again.last), wound.curve->Value(wound.last)) ||
      again.deviation() > FILLET_TOLERANCE) {
    return std::nullopt;
  }
  return again;
}

void replace_curves(const TopoDS_Edge &edge, const Fitted &by) {
  const double tolerance = std::max(1.5 * by.deviation(), Precision::Confusion());
  // The kernel may have widened the edge to hold the winding, and the builder only ever widens.
  occ::down_cast<BRep_TEdge>(edge.TShape())->Tolerance(tolerance);
  const BRep_Builder builder;
  builder.UpdateEdge(edge, by.curve, tolerance);
  for (const Side &side : by.sides) {
    builder.UpdateEdge(edge, side.on_surface, side.face, tolerance);
  }
  builder.Range(edge, by.first, by.last);
}

// Narrows `vertex` to what its `edges` need, as the kernel widens it with the winding too.
void narrow(const TopoDS_Vertex &vertex, const NCollection_List<TopoDS_Shape> &edges, const Around &faces_of) {
  const gp_Pnt point = BRep_Tool::Pnt(vertex);
  double tolerance = Precision::Confusion();
  for (const TopoDS_Shape &shape : edges) {
    const TopoDS_Edge &edge = TopoDS::Edge(shape);
    tolerance = std::max(tolerance, BRep_Tool::Tolerance(edge));
    const double at = BRep_Tool::Parameter(vertex, edge);
    double first = 0.0;
    double last = 0.0;
    const occ::handle<Geom_Curve> curve = BRep_Tool::Curve(edge, first, last);
    if (!curve.IsNull()) {
      tolerance = std::max(tolerance, 1.5 * point.Distance(curve->Value(at)));
    }
    for (const TopoDS_Shape &face : faces_of.FindFromKey(edge)) {
      const auto on_surface = BRep_Tool::CurveOnSurface(edge, TopoDS::Face(face), first, last);
      if (!on_surface.IsNull()) {
        const gp_Pnt2d uv = on_surface->Value(at);
        const gp_Pnt on_face = BRep_Tool::Surface(TopoDS::Face(face))->Value(uv.X(), uv.Y());
        tolerance = std::max(tolerance, 1.5 * point.Distance(on_face));
      }
    }
  }
  const auto stored = occ::down_cast<BRep_TVertex>(vertex.TShape());
  stored->Tolerance(std::min(tolerance, stored->Tolerance()));
}

} // namespace

void unwind_corner_edges(const TopoDS_Shape &before, const TopoDS_Shape &result) {
  // Other bodies and threads hold these, so they stay as they are.
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> kept;
  TopExp::MapShapes(before, kept);
  Around faces_of;
  TopExp::MapShapesAndAncestors(result, TopAbs_EDGE, TopAbs_FACE, faces_of);
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> ends;
  for (int i = 1; i <= faces_of.Extent(); i++) {
    const TopoDS_Edge &edge = TopoDS::Edge(faces_of.FindKey(i));
    if (kept.Contains(edge)) {
      continue;
    }
    const auto made = fitted(edge, faces_of(i));
    if (!made || !winds(*made) || made->deviation() <= FILLET_TOLERANCE) {
      continue;
    }
    if (const auto again = intersected_again(*made)) {
      replace_curves(edge, *again);
      TopExp::MapShapes(edge, TopAbs_VERTEX, ends);
    }
  }
  if (ends.IsEmpty()) {
    return;
  }
  Around edges_of;
  TopExp::MapShapesAndAncestors(result, TopAbs_VERTEX, TopAbs_EDGE, edges_of);
  for (const TopoDS_Shape &end : ends) {
    if (!kept.Contains(end)) {
      narrow(TopoDS::Vertex(end), edges_of.FindFromKey(end), faces_of);
    }
  }
}

} // namespace occara::shape
