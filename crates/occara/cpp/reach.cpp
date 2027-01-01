#include "shape.hpp"
#include <Adaptor3d_Curve.hxx>
#include <Adaptor3d_Surface.hxx>
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepBndLib.hxx>
#include <BRepClass3d_SolidClassifier.hxx>
#include <BRepExtrema_DistanceSS.hxx>
#include <BRep_Tool.hxx>
#include <BndLib.hxx>
#include <Geom2dAdaptor_Curve.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <Geom_BezierCurve.hxx>
#include <NCollection_IndexedMap.hxx>
#include <Precision.hxx>
#include <Standard_ConstructionError.hxx>
#include <Standard_Failure.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <algorithm>
#include <cmath>
#include <iterator>
#include <limits>
#include <optional>
#include <utility>
#include <vector>

// Whether two shapes come within a small distance of each other. The kernel's own search, `Shape::distance`, begins with
// the distance of two corners and measures every pair of a vertex, an edge or a face whose boxes lie nearer than that.
// This one begins with the reach and measures, in the kernel's order, only the pairs that can come so near. Where that
// can't be told it asks the kernel's own search, so that both find the same shapes near each other. They differ only where
// the kernel takes a corner for inside a solid whose box it lies outside of, which this search doesn't ask about, and for
// two straight edges, which this search measures itself.

namespace occara::shape {

namespace {

// How far apart two solutions of the kernel count as equal.
const double EQUAL = Precision::Confusion();
// How much farther than the reach the kernel searches, so that rounding decides nothing at its end.
constexpr double BEYOND = 1e-6;
// How many pieces a curved edge is cut into for each arc of its curve at least, and in all at least and at most.
constexpr size_t ARC_PIECES = 4;
constexpr size_t MIN_PIECES = 16;
constexpr size_t MAX_PIECES = 256;
// How many arcs a conic is held by.
constexpr int CONIC_ARCS = 64;
constexpr double UNKNOWN = std::numeric_limits<double>::infinity();
// How far rounding may move the nearest place of two nearly parallel lines, as a share of their lengths.
constexpr double PARALLEL_ROUNDING = 1e-7;

// A piece of an edge, all of it within `radius` of the line from `from` to `to`.
struct Piece {
  gp_XYZ from, to;
  double radius;
};

double clamped(double value) { return std::clamp(value, 0.0, 1.0); }

// The nearest places of two lines with ends, one on each.
std::pair<gp_XYZ, gp_XYZ> nearest(const Piece &a, const Piece &b) {
  const gp_XYZ along_a = a.to - a.from;
  const gp_XYZ along_b = b.to - b.from;
  const gp_XYZ between = b.from - a.from;
  const double aa = along_a.SquareModulus();
  const double bb = along_b.SquareModulus();
  double s = 0.0;
  double t = 0.0;
  if (aa <= gp::Resolution()) {
    t = bb <= gp::Resolution() ? 0.0 : clamped(-between.Dot(along_b) / bb);
  } else if (bb <= gp::Resolution()) {
    s = clamped(between.Dot(along_a) / aa);
  } else {
    // By cross products, as the usual difference of two dot products is nothing but rounding for nearly parallel lines.
    const gp_XYZ across = along_a.Crossed(along_b);
    const double square = across.SquareModulus();
    s = square > 0.0 ? clamped(between.Crossed(along_b).Dot(across) / square) : 0.0;
    t = (along_a * s - between).Dot(along_b) / bb;
    if (t < 0.0 || t > 1.0) {
      t = clamped(t);
      s = clamped((between + along_b * t).Dot(along_a) / aa);
    }
  }
  return {a.from + along_a * s, b.from + along_b * t};
}

// How far two lines with ends are apart at least.
double apart(const Piece &a, const Piece &b) {
  const auto [on_a, on_b] = nearest(a, b);
  return (on_a - on_b).Modulus() - PARALLEL_ROUNDING * ((a.to - a.from).Modulus() + (b.to - b.from).Modulus());
}

// A pole of a curve times its weight, and the weight.
struct Pole {
  gp_XYZ at;
  double weight;

  gp_XYZ place() const { return at / weight; }
};

using Arc = std::vector<Pole>;

// The two halves of a Bezier arc, or its parts before and after another `share` of it.
std::pair<Arc, Arc> parted(Arc arc, double share = 0.5) {
  Arc before;
  before.reserve(arc.size());
  // The last poles of each round, which stay in place, are the ones of the part after.
  for (size_t left = arc.size(); left > 0; left--) {
    before.push_back(arc.front());
    for (size_t i = 0; i + 1 < left; i++) {
      arc[i] = {arc[i].at * (1.0 - share) + arc[i + 1].at * share,
                arc[i].weight * (1.0 - share) + arc[i + 1].weight * share};
    }
  }
  return {before, arc};
}

// The Bezier arcs of a spline between two parameters, none when it can't be split.
std::vector<Arc> arcs(const Adaptor3d_Curve &curve, double first, double last) {
  std::vector<Arc> all;
  if (curve.GetType() == GeomAbs_BezierCurve) {
    const occ::handle<Geom_BezierCurve> whole = curve.Bezier();
    if (first < 0.0 || last > 1.0 || last - first < Precision::PConfusion()) {
      return {};
    }
    Arc arc;
    for (int i = 1; i <= whole->NbPoles(); i++) {
      arc.push_back({whole->Pole(i).XYZ() * whole->Weight(i), whole->Weight(i)});
    }
    if (last < 1.0) {
      arc = parted(std::move(arc), last).first;
    }
    if (first > 0.0) {
      arc = parted(std::move(arc), first / last).second;
    }
    all.push_back(std::move(arc));
    return all;
  }
  const auto split = occ::down_cast<Geom_BSplineCurve>(curve.BSpline()->Copy());
  split->Segment(first, last);
  const int degree = split->Degree();
  split->IncreaseMultiplicity(split->FirstUKnotIndex(), split->LastUKnotIndex(), degree);
  const int count = split->LastUKnotIndex() - split->FirstUKnotIndex();
  if (split->IsPeriodic() || split->NbPoles() != count * degree + 1) {
    return {};
  }
  for (int i = 0; i < count; i++) {
    Arc arc;
    for (int k = 1; k <= degree + 1; k++) {
      const double weight = split->Weight(i * degree + k);
      arc.push_back({split->Pole(i * degree + k).XYZ() * weight, weight});
    }
    all.push_back(std::move(arc));
  }
  return all;
}

// The line between the ends of a Bezier arc and how far its poles lie from it. The arc runs between its poles, as no
// weight is negative.
Piece piece_of(const Arc &arc) {
  const gp_XYZ from = arc.front().place();
  const gp_XYZ to = arc.back().place();
  const gp_XYZ along = to - from;
  const double length = along.SquareModulus();
  double radius = 0.0;
  for (const Pole &pole : arc) {
    const gp_XYZ off = pole.place() - from;
    const double share = length > gp::Resolution() ? clamped(off.Dot(along) / length) : 0.0;
    radius = std::max(radius, (off - along * share).Modulus());
  }
  return {from, to, radius};
}

// The arcs of a spline between two parameters, cut into short ones, none when it can't be split.
std::vector<Arc> short_arcs(const Adaptor3d_Curve &curve, double first, double last) {
  std::vector<Arc> all;
  try {
    all = arcs(curve, first, last);
  } catch (const Standard_Failure &) {
    return {};
  }
  if (all.empty()) {
    return {};
  }
  // The kernel joins knots that lie near each other, which must not have moved the curve.
  gp_XYZ end = curve.Value(first).XYZ();
  for (const Arc &arc : all) {
    if ((arc.front().place() - end).Modulus() > EQUAL) {
      return {};
    }
    end = arc.back().place();
  }
  if ((curve.Value(last).XYZ() - end).Modulus() > EQUAL) {
    return {};
  }
  const size_t wanted = std::max(ARC_PIECES * all.size(), MIN_PIECES);
  while (all.size() < wanted && 2 * all.size() <= MAX_PIECES) {
    std::vector<Arc> halves;
    halves.reserve(2 * all.size());
    for (Arc &arc : all) {
      auto [before, after] = parted(std::move(arc));
      halves.push_back(std::move(before));
      halves.push_back(std::move(after));
    }
    all = std::move(halves);
  }
  return all;
}

std::optional<std::vector<Piece>> spline_pieces(const BRepAdaptor_Curve &curve, double first, double last) {
  const std::vector<Arc> all = short_arcs(curve, first, last);
  if (all.empty() || all.size() > MAX_PIECES) {
    return std::nullopt;
  }
  std::vector<Piece> cut;
  cut.reserve(all.size());
  std::transform(all.begin(), all.end(), std::back_inserter(cut), piece_of);
  return cut;
}

// The pieces of an edge, `nullopt` when it can't be followed.
std::optional<std::vector<Piece>> pieces(const TopoDS_Edge &edge) {
  if (BRep_Tool::Degenerated(edge) || !BRep_Tool::IsGeometric(edge)) {
    return std::nullopt;
  }
  const BRepAdaptor_Curve curve(edge);
  if (!curve.Is3DCurve()) {
    return std::nullopt;
  }
  const double first = curve.FirstParameter();
  const double last = curve.LastParameter();
  if (Precision::IsInfinite(first) || Precision::IsInfinite(last)) {
    return std::nullopt;
  }
  size_t count = MIN_PIECES;
  switch (curve.GetType()) {
  case GeomAbs_Line:
    count = 1;
    break;
  case GeomAbs_Circle:
  case GeomAbs_Ellipse:
    break;
  case GeomAbs_BezierCurve:
  case GeomAbs_BSplineCurve:
    return spline_pieces(curve, first, last);
  default:
    return std::nullopt;
  }
  std::vector<Piece> cut;
  cut.reserve(count);
  const double step = (last - first) / static_cast<double>(count);
  gp_XYZ from = curve.Value(first).XYZ();
  for (size_t k = 0; k < count; k++) {
    const double start = first + step * static_cast<double>(k);
    const gp_XYZ to = curve.Value(start + step).XYZ();
    // An arc of a circle or an ellipse is farthest from its line in its middle.
    const double bulge = count == 1 ? 0.0 : (curve.Value(start + 0.5 * step).XYZ() - (from + to) * 0.5).Modulus();
    cut.push_back({from, to, bulge});
    from = to;
  }
  return cut;
}

// Points whose convex hull holds a curve between two parameters, none for a kind of curve that isn't known to be held.
std::vector<gp_XYZ> points_around(const Adaptor3d_Curve &curve, double first, double last) {
  if (Precision::IsInfinite(first) || Precision::IsInfinite(last) || last < first) {
    return {};
  }
  std::vector<gp_XYZ> points;
  const GeomAbs_CurveType kind = curve.GetType();
  if (kind == GeomAbs_BezierCurve || kind == GeomAbs_BSplineCurve) {
    for (const Arc &arc : short_arcs(curve, first, last)) {
      std::transform(arc.begin(), arc.end(), std::back_inserter(points), [](const Pole &pole) { return pole.place(); });
    }
    return points;
  }
  // An arc of a conic lies in the triangle of its ends and the place where its tangents there meet.
  const double step = (last - first) / CONIC_ARCS;
  double meet = 0.5 * step;
  switch (kind) {
  case GeomAbs_Line:
  case GeomAbs_Parabola:
    break;
  case GeomAbs_Circle:
  case GeomAbs_Ellipse:
    meet = std::tan(meet);
    break;
  case GeomAbs_Hyperbola:
    meet = std::tanh(meet);
    break;
  default:
    return {};
  }
  for (int i = 0; i < CONIC_ARCS; i++) {
    gp_Pnt at;
    gp_Vec along;
    curve.D1(first + step * i, at, along);
    points.push_back(at.XYZ());
    points.push_back(at.XYZ() + along.XYZ() * meet);
  }
  points.push_back(curve.Value(last).XYZ());
  return points;
}

// How far a box sticks out of another along any axis, `UNKNOWN` when one of them is empty.
double sticks_out(const Bnd_Box &box, const Bnd_Box &of) {
  if (box.IsVoid() || of.IsVoid()) {
    return UNKNOWN;
  }
  double inner[6];
  double outer[6];
  box.Get(inner[0], inner[1], inner[2], inner[3], inner[4], inner[5]);
  of.Get(outer[0], outer[1], outer[2], outer[3], outer[4], outer[5]);
  double most = 0.0;
  for (int i = 0; i < 3; i++) {
    most = std::max({most, outer[i] - inner[i], inner[i + 3] - outer[i + 3]});
  }
  // As far as rounding, which `BEYOND` covers.
  return most <= EQUAL ? 0.0 : most;
}

// How far an edge or a face may stick out of its box along any axis. The kernel boxes them by their kind, some by a few
// of their points only. A kind is 0 only where its box is known to hold all of it, and whatever isn't listed is `UNKNOWN`,
// which leaves the shapes to `distance`: a new kind can cost time, but no answer.
//
// Curve of an edge   | Box of the kernel (`BndLib_Add3dCurve`)    | How far it may stick out of that, and why
// -------------------|--------------------------------------------|--------------------------------------------------
// Line               | its ends                                   | 0, it runs between them
// Circle, ellipse    | its ends and where it turns back           | 0, it has no other extremes
// Parabola           | its ends and vertex, wrong when tilted     | as its arcs' triangles of chord and tangents do
// Hyperbola          | those and one turn of up to three          | the same
// Bezier, B-spline   | points along it and a guess at its bends   | as the poles of its short arcs do, which hold it
// None, at a tip     | the tip                                    | 0
// On a surface only, | points along it and a guess                | `UNKNOWN`
// offset, any other  |                                            |
//
// Surface of a face  | Box of the kernel (`BndLib_AddSurface`)    | How far it may stick out of that, and why
// -------------------|--------------------------------------------|--------------------------------------------------
// Plane              | the boxes of its edges                     | as its edges do, it lies between them
// Cylinder, cone     | the arcs at both ends                      | 0, it consists of lines between them
// Sphere             | its border and its places farthest along   | 0, it has no other extremes
//                    | an axis                                    |
// Torus, also one    | circles every 45 degrees around its tube   | the bulge of the tube between two circles
// touching itself    |                                            |
// Torus crossing     | its border, and extremes only if it isn't  | its width, as the box holds one of its places
// itself             | tilted                                     |
// Torus from below 0 | circles are missing                        | the same
// Bezier, all of it  | its poles                                  | 0, it runs between them
// B-spline in range  | the poles around the part                  | 0, the same
// Extrusion          | 33 by 33 of its points                     | as the points around its curve do, moved along
// Revolution         | 33 by 33 of its points                     | as the points around its curve do, turned
// Offset             | the one of its basis, larger by the offset | as its basis does
// Offset of a torus  | that of the torus it equals                | twice its size
// Bezier in part,    | up to 50 by 50 of its points               | `UNKNOWN`
// B-spline beyond    |                                            |
// its range, any     |                                            |
// other              |                                            |
//
// The part of its surface a face covers comes from the curves of its edges on it. The kernel takes an offset or unknown one
// from points along it and a parabola or hyperbola from its ends and vertex, so a face with one is `UNKNOWN` as well.
double beyond_box(const TopoDS_Edge &edge, const Bnd_Box &box) {
  if (BRep_Tool::Degenerated(edge)) {
    return 0.0;
  }
  if (!BRep_Tool::IsGeometric(edge)) {
    return UNKNOWN;
  }
  const BRepAdaptor_Curve curve(edge);
  if (!curve.Is3DCurve()) {
    return UNKNOWN;
  }
  switch (curve.GetType()) {
  case GeomAbs_Line:
  case GeomAbs_Circle:
  case GeomAbs_Ellipse:
    return 0.0;
  default:
    Bnd_Box around;
    for (const gp_XYZ &point : points_around(curve, curve.FirstParameter(), curve.LastParameter())) {
      around.Add(gp_Pnt(point));
    }
    return sticks_out(around, box);
  }
}

// The part of a surface a face covers.
struct Range {
  double first_u, last_u, first_v, last_v;

  bool lies_in(const Range &other) const {
    const double tolerance = Precision::Parametric(Precision::Confusion());
    return first_u >= other.first_u - tolerance && last_u <= other.last_u + tolerance &&
           first_v >= other.first_v - tolerance && last_v <= other.last_v + tolerance;
  }
};

// For a surface `offset` away from `surface`, which is 0 for `surface` itself.
double beyond_box(const Adaptor3d_Surface &surface, const Range &range, double offset, const Bnd_Box &box) {
  const auto held_by = [&](const std::vector<gp_XYZ> &points, const auto &add) {
    Bnd_Box around;
    for (const gp_XYZ &point : points) {
      add(gp_Pnt(point), around);
    }
    around.Enlarge(offset);
    return sticks_out(around, box);
  };
  switch (surface.GetType()) {
  case GeomAbs_Plane:
  case GeomAbs_Cylinder:
  case GeomAbs_Cone:
  case GeomAbs_Sphere:
    return 0.0;
  case GeomAbs_Torus: {
    const double major = surface.Torus().MajorRadius();
    const double minor = surface.Torus().MinorRadius();
    // The kernel places the circles between the axes at 0.71 of the tube's radius instead of cos 45 degrees.
    constexpr double BULGE = 0.081;
    const bool has_circles = major >= minor && range.first_v >= 0.0 && range.last_v < 3.75 * M_PI;
    // The kernel boxes the offset of a torus as the torus with the other tube.
    return has_circles && offset == 0.0 ? BULGE * minor : 2.0 * (major + minor + offset);
  }
  case GeomAbs_BezierSurface: {
    const Range whole{0.0, 1.0, 0.0, 1.0};
    return range.lies_in(whole) && whole.lies_in(range) ? 0.0 : UNKNOWN;
  }
  case GeomAbs_BSplineSurface: {
    Range whole{};
    surface.BSpline()->Bounds(whole.first_u, whole.last_u, whole.first_v, whole.last_v);
    return range.lies_in(whole) ? 0.0 : UNKNOWN;
  }
  case GeomAbs_SurfaceOfExtrusion: {
    const gp_XYZ along = surface.Direction().XYZ();
    return held_by(points_around(*surface.BasisCurve(), range.first_u, range.last_u),
                   [&](const gp_Pnt &point, Bnd_Box &around) {
                     around.Add(gp_Pnt(point.XYZ() + along * range.first_v));
                     around.Add(gp_Pnt(point.XYZ() + along * range.last_v));
                   });
  }
  case GeomAbs_SurfaceOfRevolution: {
    const gp_Ax1 axis = surface.AxeOfRevolution();
    const gp_XYZ along = axis.Direction().XYZ();
    return held_by(points_around(*surface.BasisCurve(), range.first_v, range.last_v),
                   [&](const gp_Pnt &point, Bnd_Box &around) {
                     const gp_XYZ from = axis.Location().XYZ();
                     const gp_XYZ middle = from + along * (point.XYZ() - from).Dot(along);
                     const gp_XYZ out = point.XYZ() - middle;
                     if (out.Modulus() <= EQUAL) {
                       around.Add(point);
                       return;
                     }
                     const gp_Ax2 place(gp_Pnt(middle), axis.Direction(), gp_Dir(out));
                     BndLib::Add(gp_Circ(place, out.Modulus()), range.first_u, range.last_u, 0.0, around);
                   });
  }
  case GeomAbs_OffsetSurface:
    return beyond_box(*surface.BasisSurface(), range, offset + std::abs(surface.OffsetValue()), box);
  default:
    return UNKNOWN;
  }
}

// Whether the kernel's bounds of the part of its surface a face covers hold all of it.
bool has_known_range(const TopoDS_Face &face) {
  for (TopExp_Explorer edge(face, TopAbs_EDGE); edge.More(); edge.Next()) {
    double first, last;
    const occ::handle<Geom2d_Curve> curve = BRep_Tool::CurveOnSurface(TopoDS::Edge(edge.Current()), face, first, last);
    if (curve.IsNull()) {
      return false;
    }
    const GeomAbs_CurveType kind = Geom2dAdaptor_Curve(curve).GetType();
    const bool is_conic = kind == GeomAbs_Parabola || kind == GeomAbs_Hyperbola;
    if (is_conic || kind == GeomAbs_OffsetCurve || kind == GeomAbs_OtherCurve) {
      return false;
    }
  }
  return true;
}

using ShapeMap = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

// The vertices, edges or faces of a shape with a box around each.
struct Parts {
  ShapeMap shapes;
  std::vector<Bnd_Box> boxes;
  // How far each may stick out of its box at most, to any side.
  std::vector<double> beyond;

  // `edges` are those of the shape when these are its faces.
  Parts(const TopoDS_Shape &shape, TopAbs_ShapeEnum kind, const Parts *edges = nullptr) {
    TopExp::MapShapes(shape, kind, shapes);
    boxes.reserve(shapes.Extent());
    beyond.reserve(shapes.Extent());
    for (int i = 1; i <= shapes.Extent(); i++) {
      Bnd_Box box;
      // Without the triangles a shape may hold, whose box can be too small. Pairs handed to the kernel still use them.
      BRepBndLib::Add(shapes(i), box, false);
      boxes.push_back(box);
      if (box.IsVoid()) {
        beyond.push_back(UNKNOWN);
      } else if (kind == TopAbs_EDGE) {
        beyond.push_back(TO_CORNER * beyond_box(TopoDS::Edge(shapes(i)), box));
      } else if (kind == TopAbs_FACE) {
        beyond.push_back(beyond_face(TopoDS::Face(shapes(i)), box, *edges));
      } else {
        beyond.push_back(0.0);
      }
    }
  }

private:
  // The farthest way out of a box that is left by the same length along each axis.
  static inline const double TO_CORNER = std::sqrt(3.0);

  static double beyond_face(const TopoDS_Face &face, const Bnd_Box &box, const Parts &edges) {
    if (BRep_Tool::Surface(face).IsNull()) {
      return UNKNOWN;
    }
    if (BRepAdaptor_Surface(face, false).GetType() == GeomAbs_Plane) {
      double most = 0.0;
      for (TopExp_Explorer edge(face, TopAbs_EDGE); edge.More(); edge.Next()) {
        most = std::max(most, edges.beyond[static_cast<size_t>(edges.shapes.FindIndex(edge.Current())) - 1]);
      }
      return most;
    }
    if (!has_known_range(face)) {
      return UNKNOWN;
    }
    const BRepAdaptor_Surface surface(face);
    const Range range{surface.FirstUParameter(), surface.LastUParameter(), surface.FirstVParameter(),
                      surface.LastVParameter()};
    return TO_CORNER * beyond_box(surface, range, 0.0, box);
  }
};

struct Side {
  const TopoDS_Shape &shape;
  Parts vertices, edges, faces;
  // The pieces of the edges asked for so far.
  std::vector<std::optional<std::optional<std::vector<Piece>>>> cut;

  explicit Side(const TopoDS_Shape &shape)
      : shape(shape), vertices(shape, TopAbs_VERTEX), edges(shape, TopAbs_EDGE), faces(shape, TopAbs_FACE, &edges),
        cut(edges.boxes.size()) {}

  bool is_solid() const { return shape.ShapeType() == TopAbs_SOLID || shape.ShapeType() == TopAbs_COMPSOLID; }

  // Whether this is a solid with a gap in one of its shells, for which "inside" means nothing.
  bool has_gap() const {
    if (!is_solid()) {
      return false;
    }
    for (TopExp_Explorer shell(shape, TopAbs_SHELL); shell.More(); shell.Next()) {
      ShapeMap known;
      // How often each edge runs forward more than it runs back.
      std::vector<int> runs;
      for (TopExp_Explorer edge(shell.Current(), TopAbs_EDGE); edge.More(); edge.Next()) {
        const TopAbs_Orientation way = edge.Current().Orientation();
        if ((way != TopAbs_FORWARD && way != TopAbs_REVERSED) ||
            BRep_Tool::Degenerated(TopoDS::Edge(edge.Current()))) {
          continue;
        }
        const size_t at = static_cast<size_t>(known.Add(edge.Current()));
        runs.resize(std::max(runs.size(), at));
        runs[at - 1] += way == TopAbs_FORWARD ? 1 : -1;
      }
      if (std::any_of(runs.begin(), runs.end(), [](int run) { return run != 0; })) {
        return true;
      }
    }
    return false;
  }

  const std::optional<std::vector<Piece>> &pieces_of(size_t edge) {
    if (!cut[edge]) {
      cut[edge] = pieces(TopoDS::Edge(edges.shapes(static_cast<int>(edge) + 1)));
    }
    return *cut[edge];
  }
};

class Search {
  double reach;
  double farthest;
  double best;
  bool has_found = false;
  gp_Pnt on_a, on_b;

  struct Pair {
    size_t a, b;
    double apart;
  };

  // Whether two edges stay farther apart than the search goes, `false` when that takes the kernel to tell.
  bool edges_apart(Side &a, size_t i, Side &b, size_t k) const {
    const auto &of_a = a.pieces_of(i);
    const auto &of_b = b.pieces_of(k);
    if (!of_a || !of_b) {
      return false;
    }
    return std::all_of(of_a->begin(), of_a->end(), [&](const Piece &one) {
      return std::all_of(of_b->begin(), of_b->end(), [&](const Piece &other) {
        return apart(one, other) > one.radius + other.radius + farthest + BEYOND;
      });
    });
  }

  // The same for an edge and a face.
  bool face_apart(Side &a, size_t i, const Parts &faces, size_t k) const {
    const auto &of_a = a.pieces_of(i);
    return of_a && std::all_of(of_a->begin(), of_a->end(), [&](const Piece &one) {
      Bnd_Box box;
      box.Add(gp_Pnt(one.from));
      box.Add(gp_Pnt(one.to));
      return box.Distance(faces.boxes[k]) > one.radius + faces.beyond[k] + farthest + BEYOND;
    });
  }

public:
  explicit Search(double reach) : reach(reach), farthest(reach + BEYOND), best(farthest) {}

  bool found() const { return has_found; }
  double value() const { return best; }
  const gp_Pnt &first() const { return on_a; }
  const gp_Pnt &second() const { return on_b; }

  // Nothing that counts as nearer can follow.
  bool touches() const { return has_found && best <= std::min(EQUAL, reach); }

  // `best` always is the distance between `on_a` and `on_b`.
  void found_at(const gp_Pnt &a, const gp_Pnt &b) {
    const double distance = a.Distance(b);
    // Of places equally near the kernel takes the first, but one beyond the reach must not stand for one within it.
    if (distance < (has_found && best <= reach ? best - EQUAL : best)) {
      on_a = a;
      on_b = b;
      best = distance;
      has_found = true;
    }
  }

  // Measures two straight edges, `false` when one of them isn't. The kernel loses the place where nearly parallel lines
  // cross to rounding, half of them where it is compiled with fused multiply-adds and nearly all where it isn't.
  bool measured_lines(Side &a, size_t i, Side &b, size_t k) {
    const auto &of_a = a.pieces_of(i);
    const auto &of_b = b.pieces_of(k);
    // Only a line is a single piece.
    if (!of_a || !of_b || of_a->size() != 1 || of_b->size() != 1) {
      return false;
    }
    const auto [at_a, at_b] = nearest(of_a->front(), of_b->front());
    found_at(gp_Pnt(at_a), gp_Pnt(at_b));
    return true;
  }

  // `skip` tells of a pair that needs no measuring by the kernel.
  template <typename Skip> void compare(const Parts &a, const Parts &b, const Skip &skip) {
    std::vector<Pair> pairs;
    for (size_t i = 0; i < a.boxes.size() && !touches(); i++) {
      if (a.boxes[i].IsVoid()) {
        continue;
      }
      for (size_t k = 0; k < b.boxes.size(); k++) {
        if (b.boxes[k].IsVoid()) {
          continue;
        }
        const double between = a.boxes[i].Distance(b.boxes[k]);
        if (between - best < EQUAL) {
          pairs.push_back({i, k, between});
        }
      }
    }
    std::stable_sort(pairs.begin(), pairs.end(), [](const Pair &x, const Pair &y) { return x.apart < y.apart; });
    for (const Pair &pair : pairs) {
      if (touches() || pair.apart > best + EQUAL) {
        return;
      }
      if (skip(pair.a, pair.b)) {
        continue;
      }
      const BRepExtrema_DistanceSS measured(a.shapes(static_cast<int>(pair.a) + 1),
                                            b.shapes(static_cast<int>(pair.b) + 1), a.boxes[pair.a],
                                            b.boxes[pair.b], best, EQUAL);
      if (!measured.IsDone()) {
        continue;
      }
      // All of them, as the kernel's distance is the one of its nearest places and not of its first ones.
      const auto &on_first = measured.Seq1Value();
      const auto &on_second = measured.Seq2Value();
      for (int i = 1; i <= std::min(on_first.Length(), on_second.Length()); i++) {
        found_at(on_first.Value(i).Point(), on_second.Value(i).Point());
      }
    }
  }

  // Whether a part may come near although its box doesn't. Then the pairs `compare` measures aren't all that count.
  bool boxes_hide(const Side &a, const Side &b) const {
    const auto hide = [&](const Parts &parts, const Parts &others) {
      for (size_t i = 0; i < parts.boxes.size(); i++) {
        if (parts.beyond[i] <= 0.0) {
          continue;
        }
        if (parts.boxes[i].IsVoid()) {
          return true;
        }
        for (size_t k = 0; k < others.boxes.size(); k++) {
          if (others.boxes[k].IsVoid()) {
            return true;
          }
          const double between = parts.boxes[i].Distance(others.boxes[k]);
          if (between > farthest && between <= farthest + BEYOND + parts.beyond[i] + others.beyond[k]) {
            return true;
          }
        }
      }
      return false;
    };
    const auto any = [&](const Side &one, const Side &other) {
      const auto with = [&](const Parts &parts) {
        return hide(parts, other.vertices) || hide(parts, other.edges) || hide(parts, other.faces);
      };
      return with(one.edges) || with(one.faces);
    };
    return any(a, b) || any(b, a);
  }

  void compare_all(Side &a, Side &b) {
    const auto none = [](size_t, size_t) { return false; };
    compare(a.vertices, b.vertices, none);
    compare(a.vertices, b.edges, none);
    compare(a.edges, b.vertices, none);
    compare(a.vertices, b.faces, none);
    compare(a.faces, b.vertices, none);
    compare(a.edges, b.edges, [&](size_t i, size_t k) { return edges_apart(a, i, b, k) || measured_lines(a, i, b, k); });
    compare(a.edges, b.faces, [&](size_t i, size_t k) { return face_apart(a, i, b.faces, k); });
    compare(a.faces, b.edges, [&](size_t i, size_t k) { return face_apart(b, k, a.faces, i); });
    compare(a.faces, b.faces, none);
  }

  // The first corner of `other` inside `solid`, which the kernel counts as no distance at all.
  void look_inside(const Side &solid, const Side &other) {
    if (touches() || !solid.is_solid()) {
      return;
    }
    Bnd_Box around;
    for (const Parts *parts : {&solid.vertices, &solid.edges, &solid.faces}) {
      for (size_t i = 0; i < parts->boxes.size(); i++) {
        Bnd_Box box = parts->boxes[i];
        box.Enlarge(parts->beyond[i]);
        around.Add(box);
      }
    }
    // The tolerance of the kernel's own search.
    constexpr double TOLERANCE = 0.001;
    BRepClass3d_SolidClassifier classifier(solid.shape);
    // Everything outside of a solid that is inside out counts as inside it, however far away.
    classifier.PerformInfinitePoint(TOLERANCE);
    const bool inside_out = classifier.State() == TopAbs_IN;
    for (int i = 1; i <= other.vertices.shapes.Extent(); i++) {
      const gp_Pnt at = BRep_Tool::Pnt(TopoDS::Vertex(other.vertices.shapes(i)));
      if (!inside_out && around.IsOut(at)) {
        continue;
      }
      classifier.Perform(at, TOLERANCE);
      if (classifier.State() == TopAbs_IN) {
        has_found = true;
        best = 0.0;
        on_a = on_b = at;
        return;
      }
    }
  }
};

} // namespace

// A regular sample can land on every knot of a wavy spline and miss every wave.
// The poles of each rational Bezier piece bound all of it, also between samples.
std::vector<double> Edge::spline_chords(double gap) const {
  if (edge.IsNull() || BRep_Tool::Degenerated(edge) || !(gap > 0.0)) {
    throw Standard_ConstructionError("No curve or invalid chord tolerance");
  }
  const BRepAdaptor_Curve curve(edge);
  if (curve.GetType() != GeomAbs_BezierCurve && curve.GetType() != GeomAbs_BSplineCurve) {
    return {};
  }
  const auto spans = arcs(curve, curve.FirstParameter(), curve.LastParameter());
  if (spans.empty()) {
    return {};
  }
  std::vector<double> out;
  gp_XYZ end = curve.Value(curve.FirstParameter()).XYZ();
  out.insert(out.end(), {end.X(), end.Y(), end.Z()});
  const auto add = [&](auto &self, const Arc &arc, int depth) -> void {
    const auto piece = piece_of(arc);
    if (out.size() > 3 * 8192) {
      throw Standard_ConstructionError("Cannot follow the spline within the chord tolerance");
    }
    if (piece.radius + (piece.from - end).Modulus() <= gap) {
      end = piece.to;
      out.insert(out.end(), {end.X(), end.Y(), end.Z()});
    } else if (depth > 0) {
      const auto [left, right] = parted(arc);
      self(self, left, depth - 1);
      self(self, right, depth - 1);
    } else {
      throw Standard_ConstructionError("Too many subdivisions of one spline span");
    }
  };
  for (const auto &span : spans) {
    add(add, span, 32);
  }
  return out;
}

bool Shape::distance_within(const Shape &other, double reach, double *out) const {
  if (shape.IsNull() || other.shape.IsNull()) {
    return false;
  }
  const auto farther = [&] {
    out[0] = std::numeric_limits<double>::infinity();
    std::fill(out + 1, out + 7, 0.0);
    return true;
  };
  const auto by_kernel = [&] {
    if (!distance(other, out)) {
      return false;
    }
    return out[0] <= reach || farther();
  };
  Side a(shape);
  Side b(other.shape);
  if (a.vertices.boxes.empty() || b.vertices.boxes.empty()) {
    return by_kernel();
  }
  Search search(reach);
  if (search.boxes_hide(a, b)) {
    return by_kernel();
  }
  search.compare_all(a, b);
  // Last, as it takes long and solids that touch are found by then. The boundaries of a solid and of
  // one inside it can also lie within reach of each other.
  if (!search.touches()) {
    if (!a.has_gap() && !b.has_gap()) {
      search.look_inside(a, b);
      search.look_inside(b, a);
    } else if (!search.found() || search.value() > reach) {
      return by_kernel();
    }
  }
  if (!search.found() || search.value() > reach) {
    return farther();
  }
  out[0] = search.value();
  out[1] = search.first().X();
  out[2] = search.first().Y();
  out[3] = search.first().Z();
  out[4] = search.second().X();
  out[5] = search.second().Y();
  out[6] = search.second().Z();
  return true;
}

} // namespace occara::shape
