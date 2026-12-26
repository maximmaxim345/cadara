#pragma once
#include "NCollection_DataMap.hxx"
#include "NCollection_List.hxx"
#include "TopTools_ShapeMapHasher.hxx"
#include "TopoDS_Edge.hxx"
#include "TopoDS_Wire.hxx"
#include "gp_Vec.hxx"
#include <array>
#include <optional>
#include <vector>

namespace occara::shape {

// Closed flat sections cut into edges that belong together.
struct SectionMatch {
  using Ends = std::array<std::optional<gp_Vec>, 2>;

  // The edges of each section in order around it, where the section lies.
  std::vector<std::vector<TopoDS_Edge>> edges{};
  // The edges of the sections, each with what it was cut into.
  NCollection_DataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> pieces{};

  // Whether two of `sections` face so far apart that the kernel may join the wrong corners. False when one is not flat.
  static bool needs_unrolling(const std::vector<TopoDS_Wire> &sections);
  // Matches `sections` as the kernel does in a loft.
  static SectionMatch where_they_lie(const std::vector<TopoDS_Wire> &sections);
  // Matches `sections` as the parallel stack they unroll into, `ring` when the last meets the first.
  static SectionMatch along_the_turn(const std::vector<TopoDS_Wire> &sections, bool ring);
  // Matches the sections of an open loft that runs through its first and last along `ends`, where known.
  static SectionMatch between(const std::vector<TopoDS_Wire> &sections, const Ends &ends);
};

} // namespace occara::shape
