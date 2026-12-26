#include "section_match.hpp"
#include <BRepAdaptor_Curve.hxx>
#include <BRepBuilderAPI_FindPlane.hxx>
#include <BRepFill_CompatibleWires.hxx>
#include <BRepGProp.hxx>
#include <BRepTools_WireExplorer.hxx>
#include <GProp_GProps.hxx>
#include <Geom_Plane.hxx>
#include <NCollection_Sequence.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp_Explorer.hxx>
#include <TopLoc_Location.hxx>
#include <TopoDS.hxx>
#include <algorithm>
#include <cmath>
#include <gp_Ax2.hxx>
#include <gp_Quaternion.hxx>
#include <optional>

namespace occara::shape {

namespace {

// The cosine of 80 degrees. The kernel joins wrong corners from about 88 degrees on.
constexpr double FAR_APART = 0.17364817766693041;
// The sine of the least angle between a section and the way through it that tells which side the way is on.
constexpr double ACROSS = 1e-7;
// The cosine of 135 degrees. Sections facing further apart may be the two sides of a fold.
constexpr double FOLDED = -0.70710678118654757;

struct Placement {
  gp_Pnt center;
  gp_Vec normal;
};

// How far `section` reaches from `center` along `way`.
double reach(const TopoDS_Wire &section, const gp_Pnt &center, const gp_Vec &way) {
  constexpr int SAMPLES = 16;
  double farthest = 0.0;
  for (TopExp_Explorer edge(section, TopAbs_EDGE); edge.More(); edge.Next()) {
    const BRepAdaptor_Curve curve(TopoDS::Edge(edge.Current()));
    const double from = curve.FirstParameter();
    const double step = (curve.LastParameter() - from) / SAMPLES;
    for (int i = 0; i <= SAMPLES; ++i) {
      farthest = std::max(farthest, std::abs(gp_Vec(center, curve.Value(from + step * i)).Dot(way)));
    }
  }
  return farthest;
}

// Turns the normals along the way through the sections, by the ones before and after each. `ends` are the ones known.
void face_along(std::vector<Placement> &placed, bool ring, const SectionMatch::Ends &ends) {
  const size_t count = placed.size();
  const auto before = [&](size_t i) { return i > 0 ? i - 1 : (ring ? count - 1 : 0); };
  const auto after = [&](size_t i) { return i + 1 < count ? i + 1 : (ring ? 0 : i); };
  std::vector<bool> known(count);
  for (size_t i = 0; i < count; ++i) {
    const gp_Vec along(placed[before(i)].center, placed[after(i)].center);
    const double rise = placed[i].normal.Dot(along);
    known[i] = std::abs(rise) > std::max(ACROSS * along.Magnitude(), Precision::Confusion());
    if (rise < 0.0) {
      placed[i].normal.Reverse();
    }
  }
  for (const size_t end : {size_t{0}, size_t{1}}) {
    if (ends[end]) {
      const size_t i = end == 0 ? 0 : count - 1;
      placed[i].normal = *ends[end];
      known[i] = true;
    }
  }
  if (std::find(known.begin(), known.end(), true) == known.end()) {
    known[0] = true;
  }
  // Where the way runs across a section only rounding gives it a side. It bends over there, so the section
  // faces against its neighbor.
  for (size_t pass = 1; pass < count; ++pass) {
    for (size_t i = 0; i < count; ++i) {
      for (const size_t beside : {before(i), after(i)}) {
        if (!known[i] && known[beside]) {
          if (placed[i].normal.Dot(placed[beside].normal) > 0.0) {
            placed[i].normal.Reverse();
          }
          known[i] = true;
        }
      }
    }
  }
}

// Whether the way folds straight back from `a` to `b`, which face against each other: one lies over the other
// and not beside it, as in a bowl with a thick wall.
bool folds_back(const Placement &a, const TopoDS_Wire &outline_a, const Placement &b, const TopoDS_Wire &outline_b) {
  if (a.normal.Dot(b.normal) > FOLDED) {
    return false;
  }
  const gp_Vec up = (a.normal - b.normal).Normalized();
  const gp_Vec way(a.center, b.center);
  gp_Vec aside = way - up * way.Dot(up);
  const double distance = aside.Magnitude();
  if (distance <= Precision::Confusion()) {
    return true;
  }
  aside /= distance;
  return distance < std::max(reach(outline_a, a.center, aside), reach(outline_b, b.center, aside));
}

// The middle and plane of each section, none when one is not flat. The normals point along the way through the
// sections, and keep their side where it folds back, so the sections there are not turned over.
std::optional<std::vector<Placement>> placements(const std::vector<TopoDS_Wire> &sections, bool ring,
                                                 const SectionMatch::Ends &ends = {}) {
  std::vector<Placement> placed;
  for (const TopoDS_Wire &wire : sections) {
    BRepBuilderAPI_FindPlane plane(wire);
    if (!plane.Found()) {
      return std::nullopt;
    }
    GProp_GProps props;
    BRepGProp::LinearProperties(wire, props);
    placed.push_back({props.CentreOfMass(), plane.Plane()->Axis().Direction()});
  }
  face_along(placed, ring, ends);
  bool turned = false;
  for (size_t i = 1; i < placed.size(); ++i) {
    if (turned) {
      placed[i].normal.Reverse();
    }
    if (folds_back(placed[i - 1], sections[i - 1], placed[i], sections[i])) {
      placed[i].normal.Reverse();
      turned = !turned;
    }
  }
  return placed;
}

// The turn taking the plane of `section` to the one of `before` as a frame gets carried between them.
// Made of two reflections, it is also sure of its axis for planes that face opposite ways.
gp_Quaternion turn_back(const Placement &section, const Placement &before) {
  gp_Vec way(section.center, before.center);
  if (way.Magnitude() > Precision::Confusion()) {
    way.Normalize();
    gp_Vec rest = before.normal - section.normal.Mirrored(gp_Ax2(gp_Pnt(), gp_Dir(way)));
    if (rest.Magnitude() > 0.01) {
      rest.Normalize();
      const gp_Vec axis = way.Crossed(rest);
      return gp_Quaternion(axis.X(), axis.Y(), axis.Z(), way.Dot(rest));
    }
  }
  return gp_Quaternion(section.normal, before.normal);
}

// How far a frame carried once around a ring comes back turned about the first normal.
double leftover(const gp_Quaternion &around, const gp_Vec &axis) {
  const double left = 2.0 * std::atan(gp_Vec(around.X(), around.Y(), around.Z()).Dot(axis) / around.W());
  // Half a turn goes the same way on every platform, whatever its rounding.
  return left < 1e-9 - M_PI ? M_PI : left;
}

// Moves that unroll the way into a stack of parallel sections.
// The kernel matches sections by where they lie, so a way turning by more than a right angle
// would join the inside of one to the outside of another.
std::vector<TopLoc_Location> unrolled(const std::vector<Placement> &placed, bool ring) {
  const size_t count = placed.size();
  std::vector<gp_Quaternion> turns(1);
  for (size_t i = 1; i < count; ++i) {
    turns.push_back(turns.back() * turn_back(placed[i], placed[i - 1]));
  }
  // A ring that leaves its plane comes back turned, which every leg takes its share of.
  const gp_Vec axis = placed[0].normal;
  const double left =
      ring ? leftover(turns.back() * turn_back(placed[0], placed[count - 1]), axis) : 0.0;
  std::vector<TopLoc_Location> moves;
  for (size_t i = 0; i < count; ++i) {
    const double share = -left * static_cast<double>(i) / static_cast<double>(count);
    const gp_Pnt target = placed[0].center.Translated(axis * static_cast<double>(i));
    gp_Trsf move;
    move.SetRotation(gp_Quaternion(axis, share) * turns[i]);
    move.SetTranslationPart(gp_Vec(placed[i].center.Transformed(move), target));
    moves.emplace_back(move);
  }
  return moves;
}

// Whether two sections face so far apart that the kernel may join the wrong corners.
bool far_apart(const std::vector<Placement> &placed) {
  for (size_t i = 0; i < placed.size(); ++i) {
    for (size_t j = 0; j < i; ++j) {
      if (placed[i].normal.Dot(placed[j].normal) < FAR_APART) {
        return true;
      }
    }
  }
  return false;
}

// Matches `sections` where `moves` put them.
SectionMatch matched(const std::vector<TopoDS_Wire> &sections, const std::vector<TopLoc_Location> &moves) {
  NCollection_Sequence<TopoDS_Shape> stack;
  for (size_t i = 0; i < sections.size(); ++i) {
    stack.Append(sections[i].Moved(moves[i]));
  }
  BRepFill_CompatibleWires matching(stack);
  matching.Perform();
  if (!matching.IsDone()) {
    throw StdFail_NotDone("BRepFill_CompatibleWires could not match the sections");
  }

  SectionMatch match;
  for (size_t i = 0; i < sections.size(); ++i) {
    const TopLoc_Location back = moves[i].Inverted();
    std::vector<TopoDS_Edge> edges;
    for (BRepTools_WireExplorer edge(TopoDS::Wire(matching.Shape()(static_cast<int>(i) + 1))); edge.More();
         edge.Next()) {
      edges.push_back(TopoDS::Edge(edge.Current().Moved(back)));
    }
    if (edges.empty() || (i > 0 && edges.size() != match.edges[0].size())) {
      throw StdFail_NotDone("the sections of the loft came out with different edges");
    }
    match.edges.push_back(std::move(edges));
    for (TopExp_Explorer edge(sections[i], TopAbs_EDGE); edge.More(); edge.Next()) {
      NCollection_List<TopoDS_Shape> pieces;
      for (const TopoDS_Shape &piece :
           matching.GeneratedShapes(TopoDS::Edge(edge.Current().Moved(moves[i])))) {
        pieces.Append(piece.Moved(back));
      }
      match.pieces.Bind(edge.Current(), pieces);
    }
  }
  return match;
}

} // namespace

bool SectionMatch::needs_unrolling(const std::vector<TopoDS_Wire> &sections) {
  const std::optional<std::vector<Placement>> placed = placements(sections, false);
  return placed && far_apart(*placed);
}

SectionMatch SectionMatch::between(const std::vector<TopoDS_Wire> &sections, const Ends &ends) {
  const std::optional<std::vector<Placement>> placed = placements(sections, false, ends);
  return placed && far_apart(*placed) ? matched(sections, unrolled(*placed, false)) : where_they_lie(sections);
}

SectionMatch SectionMatch::where_they_lie(const std::vector<TopoDS_Wire> &sections) {
  return matched(sections, std::vector<TopLoc_Location>(sections.size()));
}

SectionMatch SectionMatch::along_the_turn(const std::vector<TopoDS_Wire> &sections, bool ring) {
  const std::optional<std::vector<Placement>> placed = placements(sections, ring);
  if (!placed) {
    throw StdFail_NotDone("a section of the loft is not flat");
  }
  return matched(sections, unrolled(*placed, ring));
}

} // namespace occara::shape
