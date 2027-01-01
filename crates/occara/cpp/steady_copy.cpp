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
#include <unordered_map>
#include <vector>

namespace occara::shape {
namespace {

using ShapeSet = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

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

// The place of each of `count` shapes in the given order, their own in order 0, the reverse in order 1, so that any two
// swap, and shuffled in the others. Written out, as `std::shuffle` differs between standard libraries and every platform
// has to build the same.
std::vector<size_t> ranks(size_t count, unsigned order) {
  std::vector<size_t> rank(count);
  std::iota(rank.begin(), rank.end(), 0);
  if (order == 1) {
    std::reverse(rank.begin(), rank.end());
  } else if (order > 1) {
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

// A blank falls into each bucket alike, so even the last of 10,000 shapes needs only about 10 for each bucket. This many
// take less than 100 MB for each kind of 10,000 shapes.
constexpr size_t BLANKS_PER_BUCKET = 32;

// `TopTools_ShapeMapHasher` of a shape at `address`, whose location has the hash `location`, 0 when it has none.
size_t hash_at(const TopoDS_TShape *address, size_t location) {
  return location == 0 ? opencascade::hash(address)
                       : opencascade::MurmurHash::hash_combine(address, sizeof(address), location);
}

// Makes `copy` put each of `shapes` at an address whose bucket follows its `rank`, until it looked at `most_probes`. A
// shape hashes by its address and its location, so one blank can serve any of the locations.
void take_seats(TopologyCopy &copy, const ShapeSet &shapes, const std::vector<size_t> &rank, size_t most_probes) {
  const size_t buckets = bucket_count(shapes), count = rank.size();
  std::vector<occ::handle<TopoDS_TShape>> refused;
  for (const TopAbs_ShapeEnum type : {TopAbs_FACE, TopAbs_EDGE, TopAbs_VERTEX}) {
    // The shapes still without a seat at each location, by the bucket they belong in.
    using Wanted = std::unordered_map<size_t, std::vector<TopoDS_Shape>>;
    std::unordered_map<size_t, Wanted> by_location;
    for (size_t i = 0; i < count; ++i) {
      const TopoDS_Shape &sub = shapes(static_cast<int>(i) + 1);
      if (sub.ShapeType() == type) {
        by_location[std::hash<TopLoc_Location>{}(sub.Location())][rank[i] * buckets / count].push_back(sub);
      }
    }
    std::vector<std::pair<size_t, Wanted>> groups(by_location.begin(), by_location.end());
    size_t blanks = BLANKS_PER_BUCKET * buckets;
    while (!groups.empty()) {
      if (blanks-- == 0 || most_probes < groups.size()) {
        return;
      }
      most_probes -= groups.size();
      const occ::handle<TopoDS_TShape> seat = blank(type);
      const auto group = std::find_if(groups.begin(), groups.end(), [&](auto &group) {
        const auto wanted = group.second.find(hash_at(seat.get(), group.first) % buckets);
        if (wanted == group.second.end()) {
          return false;
        }
        copy.place(wanted->second.back(), seat);
        wanted->second.pop_back();
        if (wanted->second.empty()) {
          group.second.erase(wanted);
        }
        return true;
      });
      if (group == groups.end()) {
        // Held until the end, so the next one gets another address.
        refused.push_back(seat);
      } else if (group->second.empty()) {
        std::swap(*group, groups.back());
        groups.pop_back();
      }
    }
  }
}

} // namespace

TopologyCopy steady_copy(const TopoDS_Shape &solid, const NCollection_List<TopoDS_Shape> &opened, double offset,
                         double tolerance, unsigned order, size_t most_probes) {
  const ShapeSet shapes = offset_shapes(solid, opened, offset, tolerance);
  TopologyCopy copy(true);
  take_seats(copy, shapes, ranks(static_cast<size_t>(shapes.Extent()), order), most_probes);
  copy.add(solid);
  return copy;
}

} // namespace occara::shape
