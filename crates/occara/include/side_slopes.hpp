#pragma once
#include "Geom_BSplineCurve.hxx"
#include "TopoDS_Edge.hxx"
#include "TopoDS_Shape.hxx"
#include "TopoDS_Wire.hxx"
#include "gp_Vec.hxx"
#include <vector>

namespace occara::shape {

// The faces of a body beside a flat section, and the slopes a loft continuing them leaves the section with.
struct SideFaces {
  enum class Problem { None, Missing, Flat };

  Problem problem = Problem::None;
  // Whether an edge had two faces a loft could continue.
  bool unclear = false;
  // One face per edge of the section, in the order given.
  std::vector<TopoDS_Shape> faces{};
  // The normal of the section on the side where the loft lies.
  gp_Vec out{};

  // Finds the faces of `body` along the `edges` around a section. The loft goes out of the body, or into it when it
  // `cuts`. `way`, which leads to the section beside it, decides only where the body lies on neither side or on both.
  static SideFaces beside(const std::vector<TopoDS_Edge> &edges, const TopoDS_Shape &body, const gp_Vec &way,
                          bool cuts);
  // The slope along each of `curves`, the curves of the edges, 1 long on average, along the way through the loft.
  // That comes in from `out` at its `last` section. `next` are the curves of the section beside it. Sets
  // `problem` when a face lies too flat to be continued.
  std::vector<occ::handle<Geom_BSplineCurve>> slopes(const std::vector<occ::handle<Geom_BSplineCurve>> &curves,
                                                     const std::vector<occ::handle<Geom_BSplineCurve>> &next,
                                                     bool last);
};

} // namespace occara::shape
