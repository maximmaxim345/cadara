#include "side_slopes.hpp"
#include "section_match.hpp"
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepClass3d_SolidClassifier.hxx>
#include <BRepClass_FaceClassifier.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepGProp.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <Bnd_Box.hxx>
#include <GCPnts_AbscissaPoint.hxx>
#include <GProp_GProps.hxx>
#include <GeomAPI_PointsToBSpline.hxx>
#include <GeomAPI_ProjectPointOnSurf.hxx>
#include <GeomAdaptor_Curve.hxx>
#include <GeomLProp_SLProps.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Face.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <gp_Mat.hxx>
#include <memory>

namespace occara::shape {

namespace {

// How far an edge of the section may lie off a face beside it.
constexpr double BESIDE = 1e-5;
// The sine of the least angle between the section and a face the loft continues.
constexpr double LEAST_RISE = 0.02;
// Normals closer than this, in radians, belong to faces that run smoothly into each other.
constexpr double SMOOTH = 2e-3;
constexpr int SAMPLES = 32;

struct Spot {
  gp_Pnt at;
  gp_Vec along;
};

Spot spot(const Adaptor3d_Curve &curve, double part) {
  Spot spot;
  curve.D1(curve.FirstParameter() + (curve.LastParameter() - curve.FirstParameter()) * part, spot.at, spot.along);
  spot.along.Normalize();
  return spot;
}

double distance(const gp_Pnt &point, const TopoDS_Face &face) {
  const BRepExtrema_DistShapeShape nearest(BRepBuilderAPI_MakeVertex(point).Vertex(), face);
  return nearest.IsDone() && nearest.NbSolution() > 0 ? nearest.Value() : RealLast();
}

// Finds the normals of a face beside it.
class Normals {
public:
  explicit Normals(const TopoDS_Face &face) : surface(BRep_Tool::Surface(face)) {}

  gp_Vec at(const gp_Pnt &point) {
    if (first) {
      nearest.Init(point, surface);
      first = false;
    } else {
      nearest.Perform(point);
    }
    if (nearest.NbPoints() == 0) {
      throw StdFail_NotDone("a face beside the section has no point next to it");
    }
    double u = 0.0;
    double v = 0.0;
    nearest.LowerDistanceParameters(u, v);
    GeomLProp_SLProps props(surface, u, v, 1, Precision::Confusion());
    if (!props.IsNormalDefined()) {
      throw StdFail_NotDone("a face beside the section has no normal there");
    }
    return props.Normal();
  }

private:
  occ::handle<Geom_Surface> surface;
  GeomAPI_ProjectPointOnSurf nearest;
  bool first = true;
};

// The direction in the face across the edge, zero where the face runs along the edge's own normal.
gp_Vec across(const gp_Vec &face_normal, const gp_Vec &along) {
  gp_Vec across = face_normal.Crossed(along);
  if (across.Magnitude() > gp::Resolution()) {
    across.Normalize();
  }
  return across;
}

// The faces the whole of `edge` runs along.
std::vector<TopoDS_Face> faces_along(const TopoDS_Edge &edge, const std::vector<std::pair<TopoDS_Face, Bnd_Box>> &faces) {
  const BRepAdaptor_Curve curve(edge);
  std::vector<gp_Pnt> points;
  for (const double part : {0.5, 0.02, 0.98, 0.21, 0.77}) {
    points.push_back(spot(curve, part).at);
  }
  std::vector<TopoDS_Face> found;
  for (const auto &[face, box] : faces) {
    bool beside = true;
    for (size_t i = 0; beside && i < points.size(); ++i) {
      beside = !box.IsOut(points[i]) && distance(points[i], face) <= BESIDE;
    }
    if (beside) {
      found.push_back(face);
    }
  }
  return found;
}

// The flat face inside `edges`.
TopoDS_Face inside(const std::vector<TopoDS_Edge> &edges) {
  BRep_Builder builder;
  TopoDS_Wire wire;
  builder.MakeWire(wire);
  for (const TopoDS_Edge &edge : edges) {
    builder.Add(wire, edge);
  }
  wire.Closed(true);
  BRepBuilderAPI_MakeFace face(wire, true);
  if (!face.IsDone()) {
    throw StdFail_NotDone("a section of the loft is not flat");
  }
  return face.Face();
}

// On which side of a section something lies, as its edges see it.
struct Sides {
  bool above = false;
  bool below = false;

  // Counts an edge, which has no say when it sees something on both sides.
  void count(bool sees_above, bool sees_below) {
    above |= sees_above && !sees_below;
    below |= sees_below && !sees_above;
  }
  // 1 above, -1 below and 0 when it lies on neither side or on both.
  double clear() const { return above == below ? 0.0 : (above ? 1.0 : -1.0); }
};

// The sides of `section` on which the solids of `body` lie along its `edges`.
Sides material(const std::vector<TopoDS_Edge> &edges, const TopoDS_Face &section, const gp_Vec &normal,
               const TopoDS_Shape &body) {
  std::vector<std::unique_ptr<BRepClass3d_SolidClassifier>> solids;
  for (TopExp_Explorer solid(body, TopAbs_SOLID); solid.More(); solid.Next()) {
    solids.push_back(std::make_unique<BRepClass3d_SolidClassifier>(solid.Current()));
  }
  const auto filled = [&](const gp_Pnt &point) {
    return std::any_of(solids.begin(), solids.end(), [&](const auto &solid) {
      solid->Perform(point, Precision::Confusion());
      return solid->State() == TopAbs_IN;
    });
  };
  GProp_GProps outline;
  BRepGProp::LinearProperties(section, outline);
  // Further in than up, so a face that leans over the section stays outside.
  const double in = outline.Mass() * 1e-3;
  const double up = in / 100.0;
  Sides sides;
  for (const TopoDS_Edge &edge : edges) {
    const Spot middle = spot(BRepAdaptor_Curve(edge), 0.5);
    gp_Vec inward = normal.Crossed(middle.along) * in;
    if (BRepClass_FaceClassifier(section, middle.at.Translated(inward), Precision::Confusion()).State() != TopAbs_IN) {
      inward.Reverse();
    }
    const gp_Pnt at = middle.at.Translated(inward);
    sides.count(filled(at.Translated(normal * up)), filled(at.Translated(normal * -up)));
  }
  return sides;
}

// A face beside an edge as the loft sees it.
struct Beside {
  TopoDS_Face face;
  gp_Vec normal;
  // How steeply it rises off the section, 1 when straight along the normal of the section.
  double rise;
  // Where the face goes on from the edge, along the normal of the section, 0 when it does on both sides.
  double body;
};

std::vector<Beside> candidates(const TopoDS_Edge &edge, const std::vector<std::pair<TopoDS_Face, Bnd_Box>> &faces,
                               const gp_Vec &section_normal) {
  const BRepAdaptor_Curve curve(edge);
  const Spot middle = spot(curve, 0.5);
  std::vector<Beside> found;
  for (const TopoDS_Face &face : faces_along(edge, faces)) {
    const gp_Vec normal = Normals(face).at(middle.at);
    const gp_Vec up = across(normal, middle.along);
    const double rise = up.Dot(section_normal);
    if (std::abs(rise) < LEAST_RISE) {
      continue;
    }
    constexpr double STEP = 0.01;
    const bool above = distance(middle.at.Translated(up * STEP), face) < STEP / 2.0;
    const bool below = distance(middle.at.Translated(up * -STEP), face) < STEP / 2.0;
    const double body = above == below ? 0.0 : (above ? rise : -rise);
    found.push_back({face, normal, std::abs(rise), body});
  }
  return found;
}

// How far the next section lies from each place of a section, evened out to a slope across the section, so a bend's
// outside rises further than its inside and the loft keeps its width.
struct Reach {
  gp_Pnt center{};
  gp_Vec grows{};

  Reach(const std::vector<occ::handle<Geom_BSplineCurve>> &curves,
        const std::vector<occ::handle<Geom_BSplineCurve>> &next, const std::vector<double> &lengths) {
    std::vector<std::pair<gp_Pnt, double>> places;
    std::vector<double> shares;
    double all = 0.0;
    double mean = 0.0;
    gp_XYZ middle(0.0, 0.0, 0.0);
    for (size_t i = 0; i < curves.size(); ++i) {
      for (int k = 0; k <= SAMPLES; ++k) {
        const double part = static_cast<double>(k) / SAMPLES;
        const gp_Pnt at = curves[i]->Value(part);
        const double share = lengths[i] * (k == 0 || k == SAMPLES ? 0.5 : 1.0);
        places.emplace_back(at, at.Distance(next[i]->Value(part)));
        shares.push_back(share);
        all += share;
        mean += share * places.back().second;
        middle += at.XYZ() * share;
      }
    }
    mean /= all;
    center = gp_Pnt(middle / all);
    // The best even growth in the plane of the section, whose third axis has no spread.
    gp_Mat spread(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    gp_XYZ pull(0.0, 0.0, 0.0);
    for (size_t i = 0; i < places.size(); ++i) {
      const gp_XYZ off = places[i].first.XYZ() - center.XYZ();
      for (int row = 1; row <= 3; ++row) {
        for (int column = 1; column <= 3; ++column) {
          spread(row, column) += shares[i] * off.Coord(row) * off.Coord(column);
        }
      }
      pull += off * (shares[i] * (places[i].second / mean - 1.0));
    }
    const double size = spread(1, 1) + spread(2, 2) + spread(3, 3);
    for (int axis = 1; axis <= 3; ++axis) {
      spread(axis, axis) += size * 1e-9;
    }
    grows = gp_Vec(pull.Multiplied(spread.Inverted()));
    double least = 0.0;
    for (const auto &[at, reach] : places) {
      least = std::min(least, grows.Dot(gp_Vec(center, at)));
    }
    if (grows.Magnitude() * std::sqrt(size / all) < 1e-9) {
      grows = gp_Vec();
    } else if (least < -0.9) {
      grows *= -0.9 / least;
    }
  }

  double at(const gp_Pnt &place) const { return 1.0 + grows.Dot(gp_Vec(center, place)); }
};

} // namespace

SideFaces SideFaces::beside(const std::vector<TopoDS_Edge> &edges, const TopoDS_Shape &body, const gp_Vec &way,
                            bool cuts) {
  std::vector<std::pair<TopoDS_Face, Bnd_Box>> all;
  for (TopExp_Explorer face(body, TopAbs_FACE); face.More(); face.Next()) {
    Bnd_Box box;
    BRepBndLib::Add(face.Current(), box);
    box.Enlarge(BESIDE);
    all.emplace_back(TopoDS::Face(face.Current()), box);
  }

  SideFaces sides;
  const TopoDS_Face section = inside(edges);
  const gp_Vec normal = BRepAdaptor_Surface(section).Plane().Axis().Direction();
  std::vector<std::vector<Beside>> found;
  Sides continued;
  for (const TopoDS_Edge &edge : edges) {
    found.push_back(candidates(edge, all, normal));
    if (found.back().empty()) {
      sides.problem = faces_along(edge, all).empty() ? Problem::Missing : Problem::Flat;
      return sides;
    }
    const auto seen = [&](double sign) {
      return std::any_of(found.back().begin(), found.back().end(),
                         [&](const Beside &side) { return side.body * sign > 0.0; });
    };
    continued.count(seen(1.0), seen(-1.0));
  }
  // The way to the next section only decides where the body can't, or a small edit could turn the loft around.
  const Sides solid = material(edges, section, normal, body);
  double side = way.Dot(normal);
  if (solid.clear() != 0.0) {
    side = cuts ? solid.clear() : -solid.clear();
  } else if (!solid.above && continued.clear() != 0.0) {
    // The rim of a pocket or a hole, whose walls end at the section.
    side = -continued.clear();
  }
  const double off = side < 0.0 ? -1.0 : 1.0;
  sides.out = normal * off;
  for (const std::vector<Beside> &beside : found) {
    // A face that ends at the section comes first, as the loft goes on from it, then the steeper one.
    const auto worse = [&](const Beside &a, const Beside &b) {
      const bool back_a = a.body * off < 0.0;
      const bool back_b = b.body * off < 0.0;
      return back_a != back_b ? back_a : a.rise < b.rise;
    };
    const Beside *best = &beside.front();
    for (const Beside &side : beside) {
      if (worse(*best, side)) {
        best = &side;
      }
    }
    for (const Beside &side : beside) {
      const bool same_way = (side.body * off < 0.0) == (best->body * off < 0.0);
      if (same_way && side.normal.CrossMagnitude(best->normal) > 0.02) {
        sides.unclear = true;
      }
    }
    sides.faces.push_back(best->face);
  }
  return sides;
}

std::vector<occ::handle<Geom_BSplineCurve>>
SideFaces::slopes(const std::vector<occ::handle<Geom_BSplineCurve>> &curves,
                  const std::vector<occ::handle<Geom_BSplineCurve>> &next, bool last) {
  const size_t count = curves.size();
  const gp_Vec normal = last ? out.Reversed() : out;
  // Every slope rises off the section alike, so the slopes of two edges agree at the corner between them. What is
  // left is how far each leans along its edge, which the corners set.
  std::vector<std::array<gp_Vec, SAMPLES + 1>> up(count);
  std::vector<std::array<Spot, SAMPLES + 1>> spots(count);
  std::vector<std::array<gp_Vec, 2>> normals(count);
  std::vector<double> lengths(count);
  for (size_t i = 0; i < count; ++i) {
    const GeomAdaptor_Curve curve(curves[i]);
    Normals face(TopoDS::Face(faces[i]));
    lengths[i] = GCPnts_AbscissaPoint::Length(curve);
    for (int k = 0; k <= SAMPLES; ++k) {
      spots[i][k] = spot(curve, static_cast<double>(k) / SAMPLES);
      const gp_Vec face_normal = face.at(spots[i][k].at);
      const gp_Vec rising = across(face_normal, spots[i][k].along);
      const double rise = rising.Dot(normal);
      if (std::abs(rise) < LEAST_RISE) {
        problem = Problem::Flat;
        return {};
      }
      up[i][k] = rising / rise;
      if (k == 0 || k == SAMPLES) {
        normals[i][k == 0 ? 0 : 1] = face_normal;
      }
    }
  }

  // The slope at the corner before each edge, with how far it leans along that edge and the one before.
  struct Corner {
    gp_Vec slope;
    bool sharp;
    double before;
    double after;
  };
  std::vector<Corner> corners(count);
  bool any_sharp = false;
  for (size_t i = 0; i < count; ++i) {
    const size_t before = (i + count - 1) % count;
    const gp_Vec &a = normals[before][1];
    const gp_Vec &b = normals[i][0];
    const gp_Vec both = a.Crossed(b);
    if (both.Magnitude() < SMOOTH) {
      corners[i] = {(up[before][SAMPLES] + up[i][0]) / 2.0, false, 0.0, 0.0};
      continue;
    }
    const double rise = both.Dot(normal);
    if (std::abs(rise) < LEAST_RISE * both.Magnitude()) {
      problem = Problem::Flat;
      return {};
    }
    const gp_Vec slope = both / rise;
    corners[i] = {slope, true, (slope - up[before][SAMPLES]).Dot(spots[before][SAMPLES].along),
                  (slope - up[i][0]).Dot(spots[i][0].along)};
    any_sharp = true;
  }
  // Between two sharp corners the lean changes evenly over all the edges that run smoothly into each other.
  for (size_t i = 0; any_sharp && i < count; ++i) {
    if (!corners[i].sharp) {
      continue;
    }
    double run = lengths[i];
    size_t end = (i + 1) % count;
    for (; !corners[end].sharp; end = (end + 1) % count) {
      run += lengths[end];
    }
    double gone = lengths[i];
    for (size_t at = (i + 1) % count; at != end; at = (at + 1) % count) {
      const double lean = corners[i].after + (corners[end].before - corners[i].after) * gone / run;
      corners[at].slope += spots[at][0].along * lean;
      corners[at].before = corners[at].after = lean;
      gone += lengths[at];
    }
  }

  const Reach reach(curves, next, lengths);
  std::vector<NCollection_Array1<gp_Pnt>> fields;
  double total = 0.0;
  double around = 0.0;
  for (size_t i = 0; i < count; ++i) {
    const Corner &from = corners[i];
    const Corner &to = corners[(i + 1) % count];
    NCollection_Array1<gp_Pnt> field(1, SAMPLES + 1);
    for (int k = 0; k <= SAMPLES; ++k) {
      const double part = static_cast<double>(k) / SAMPLES;
      const gp_Vec lean = spots[i][k].along * (from.after * (1.0 - part) + to.before * part);
      const gp_Vec slope = (k == 0 ? from.slope : (k == SAMPLES ? to.slope : up[i][k] + lean)) * reach.at(spots[i][k].at);
      field(k + 1) = gp_Pnt(slope.XYZ());
      total += slope.Magnitude() * lengths[i];
    }
    around += lengths[i] * (SAMPLES + 1);
    fields.push_back(field);
  }

  std::vector<occ::handle<Geom_BSplineCurve>> slopes;
  for (NCollection_Array1<gp_Pnt> &field : fields) {
    NCollection_Array1<double> parts(1, SAMPLES + 1);
    double bend = 0.0;
    for (int k = 0; k <= SAMPLES; ++k) {
      const double part = static_cast<double>(k) / SAMPLES;
      parts(k + 1) = part;
      field(k + 1).ChangeCoord() *= around / total;
    }
    for (int k = 0; k <= SAMPLES; ++k) {
      const double part = parts(k + 1);
      const gp_XYZ straight = field(1).XYZ() * (1.0 - part) + field(SAMPLES + 1).XYZ() * part;
      bend = std::max(bend, (field(k + 1).XYZ() - straight).Modulus());
    }
    if (bend < 1e-9) {
      NCollection_Array1<gp_Pnt> poles(1, 2);
      poles(1) = field(1);
      poles(2) = field(SAMPLES + 1);
      NCollection_Array1<double> knots(1, 2);
      knots(1) = 0.0;
      knots(2) = 1.0;
      NCollection_Array1<int> multiplicities(1, 2);
      multiplicities.Init(2);
      slopes.push_back(new Geom_BSplineCurve(poles, knots, multiplicities, 1));
      continue;
    }
    const GeomAPI_PointsToBSpline fit(field, parts, 3, 8, GeomAbs_C2, 1e-6);
    if (!fit.IsDone()) {
      throw StdFail_NotDone("GeomAPI_PointsToBSpline could not follow the faces beside a section");
    }
    slopes.push_back(fit.Curve());
  }
  return slopes;
}

} // namespace occara::shape
