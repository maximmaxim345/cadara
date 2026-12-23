#include "section_match.hpp"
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
#include <cmath>
#include <gp_Ax2.hxx>
#include <gp_Quaternion.hxx>

namespace occara::shape {

namespace {

// The cosine of 80 degrees. The kernel joins wrong corners from about 88 degrees on.
constexpr double FAR_APART = 0.17364817766693041;

struct Placement {
  gp_Pnt center;
  gp_Vec normal;
};

// The middle and plane of each section, the normals all pointing along the way through them.
std::vector<Placement> placements(const std::vector<TopoDS_Wire> &sections, bool ring) {
  std::vector<Placement> placed;
  for (const TopoDS_Wire &wire : sections) {
    BRepBuilderAPI_FindPlane plane(wire);
    if (!plane.Found()) {
      throw StdFail_NotDone("a section of the loft is not flat");
    }
    GProp_GProps props;
    BRepGProp::LinearProperties(wire, props);
    placed.push_back({props.CentreOfMass(), plane.Plane()->Axis().Direction()});
  }
  const size_t count = placed.size();
  for (size_t i = 0; i < count; ++i) {
    const size_t before = i > 0 ? i - 1 : (ring ? count - 1 : 0);
    const size_t after = i + 1 < count ? i + 1 : (ring ? 0 : i);
    const gp_Vec along(placed[before].center, placed[after].center);
    if (placed[i].normal.Dot(along) < 0.0) {
      placed[i].normal.Reverse();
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
  const std::vector<Placement> placed = placements(sections, false);
  for (size_t i = 0; i < placed.size(); ++i) {
    for (size_t j = 0; j < i; ++j) {
      if (placed[i].normal.Dot(placed[j].normal) < FAR_APART) {
        return true;
      }
    }
  }
  return false;
}

SectionMatch SectionMatch::where_they_lie(const std::vector<TopoDS_Wire> &sections) {
  return matched(sections, std::vector<TopLoc_Location>(sections.size()));
}

SectionMatch SectionMatch::along_the_turn(const std::vector<TopoDS_Wire> &sections, bool ring) {
  return matched(sections, unrolled(placements(sections, ring), ring));
}

} // namespace occara::shape
