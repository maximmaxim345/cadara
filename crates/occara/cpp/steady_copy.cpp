#include "steady_copy.hpp"

#include <BRepLib.hxx>
#include <BRepOffset_Analyse.hxx>
#include <BRepOffset_Interval.hxx>
#include <BRep_Builder.hxx>
#include <BRep_TEdge.hxx>
#include <BRep_TFace.hxx>
#include <BRep_TVertex.hxx>
#include <BRep_Tool.hxx>
#include <NCollection_IndexedMap.hxx>
#include <Precision.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>

#include <algorithm>
#include <cmath>
#include <numeric>
#include <random>
#include <vector>

namespace occara::shape {
namespace {

using ShapeSet = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

TopoDS_Shape without_location(const TopoDS_Shape &sub) {
  return sub.Located(TopLoc_Location()).Oriented(TopAbs_FORWARD);
}

// The faces, edges and corners `BRepOffset_MakeOffset::BuildOffsetByArc` keeps in its map, as it adds them: the faces,
// the edges that get a tube and the corners that get a ball.
ShapeSet offset_shapes(const TopoDS_Shape &solid, const NCollection_List<TopoDS_Shape> &opened, double offset,
                       double tolerance) {
  ShapeSet left_out;
  for (const TopoDS_Shape &face : opened) {
    left_out.Add(face);
  }
  TopoDS_Compound kept;
  const BRep_Builder builder;
  builder.MakeCompound(kept);
  for (TopExp_Explorer it(solid, TopAbs_FACE); it.More(); it.Next()) {
    if (!left_out.Contains(it.Current())) {
      builder.Add(kept, it.Current());
    }
  }
  tolerance = std::max(tolerance, BRep_Tool::MaxTolerance(kept, TopAbs_VERTEX));
  const double share = std::min(tolerance / (std::abs(offset * 0.5) + Precision::Confusion()), 1.0);
  const BRepOffset_Analyse analyse(kept, 4.0 * std::asin(share));
  const ChFiDS_TypeOfConcavity parting = offset < 0.0 ? ChFiDS_Concave : ChFiDS_Convex;

  ShapeSet shapes;
  NCollection_List<TopoDS_Shape> faces;
  BRepLib::SortFaces(kept, faces);
  for (const TopoDS_Shape &face : faces) {
    shapes.Add(face);
  }
  for (TopExp_Explorer it(kept, TopAbs_EDGE); it.More(); it.Next()) {
    const auto &types = analyse.Type(TopoDS::Edge(it.Current()));
    if (analyse.Ancestors(it.Current()).Extent() == 2 && !types.IsEmpty() && types.First().Type() == parting) {
      shapes.Add(it.Current());
    }
  }
  for (TopExp_Explorer it(kept, TopAbs_VERTEX); it.More(); it.Next()) {
    NCollection_List<TopoDS_Shape> edges;
    analyse.Edges(TopoDS::Vertex(it.Current()), parting, edges);
    if (edges.Extent() >= 3 && edges.Extent() == analyse.Ancestors(it.Current()).Extent()) {
      shapes.Add(it.Current());
    }
  }
  return shapes;
}

// How many buckets the kernel's map has once it holds `shapes`.
size_t bucket_count(const ShapeSet &shapes) {
  NCollection_DataMap<TopoDS_Shape, bool, TopTools_ShapeMapHasher> map;
  for (const TopoDS_Shape &sub : shapes) {
    map.Bind(sub, true);
  }
  return map.NbBuckets();
}

// The place of each of `count` shapes in the given order, their own in order 0 and shuffled in the others. Written out,
// as `std::shuffle` differs between standard libraries and every platform has to build the same.
std::vector<size_t> ranks(size_t count, unsigned order) {
  std::vector<size_t> rank(count);
  std::iota(rank.begin(), rank.end(), 0);
  if (order > 0) {
    std::mt19937 random(order);
    for (size_t left = count; left > 1; --left) {
      std::swap(rank[left - 1], rank[random() % left]);
    }
  }
  return rank;
}

occ::handle<TopoDS_TShape> blank(TopAbs_ShapeEnum type) {
  switch (type) {
  case TopAbs_FACE:
    return new BRep_TFace;
  case TopAbs_EDGE:
    return new BRep_TEdge;
  default:
    return new BRep_TVertex;
  }
}

} // namespace

TopologyCopy steady_copy(const TopoDS_Shape &solid, const NCollection_List<TopoDS_Shape> &opened, double offset,
                         double tolerance, unsigned order) {
  const ShapeSet shapes = offset_shapes(solid, opened, offset, tolerance);
  const size_t buckets = bucket_count(shapes);
  const size_t count = static_cast<size_t>(shapes.Extent());
  const std::vector<size_t> rank = ranks(count, order);

  // The seats still to be found, one list for each kind of shape at each location.
  struct Group {
    TopAbs_ShapeEnum type;
    TopLoc_Location location;
    std::vector<std::vector<TopoDS_Shape>> wanted;
    size_t left = 0;
  };
  std::vector<Group> groups;
  TopologyCopy copy;
  ShapeSet placed;
  for (size_t i = 0; i < count; ++i) {
    const TopoDS_Shape &sub = shapes(static_cast<int>(i) + 1);
    const TopoDS_Shape key = without_location(sub);
    if (placed.Contains(key)) {
      continue;
    }
    placed.Add(key);
    auto group = std::find_if(groups.begin(), groups.end(), [&](const Group &g) {
      return g.type == sub.ShapeType() && g.location == sub.Location();
    });
    if (group == groups.end()) {
      groups.push_back({sub.ShapeType(), sub.Location(), std::vector<std::vector<TopoDS_Shape>>(buckets)});
      group = groups.end() - 1;
    }
    group->wanted[rank[i] * buckets / count].push_back(key);
    ++group->left;
  }
  // Blanks that fall into no wanted bucket are held until the end, so the next one gets another address.
  std::vector<occ::handle<TopoDS_TShape>> refused;
  for (Group &group : groups) {
    while (group.left > 0) {
      const occ::handle<TopoDS_TShape> seat = blank(group.type);
      TopoDS_Shape probe;
      probe.TShape(seat);
      probe.Location(group.location);
      auto &wanted = group.wanted[TopTools_ShapeMapHasher{}(probe) % buckets];
      if (wanted.empty()) {
        refused.push_back(seat);
        continue;
      }
      copy.place(wanted.back(), seat);
      wanted.pop_back();
      --group.left;
    }
  }
  copy.add(solid);
  return copy;
}

} // namespace occara::shape
