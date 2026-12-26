#pragma once
#include "Geom_BSplineSurface.hxx"
#include "TopoDS_Face.hxx"
#include "TopoDS_Solid.hxx"
#include <array>
#include <vector>

namespace occara::shape {

using SideSurface = occ::handle<Geom_BSplineSurface>;

// Whether `side` runs back over itself along the loft, on the same line or in the same surface. A side that turns
// round and comes back beside itself, as at the rim of a crater, does not. The kernel's check for shapes that cross
// themselves takes layers that lie on each other for one.
bool folds(const SideSurface &side);

// The solid between surfaces that run from the first section of a loft to its last and join in order around it.
struct LoftSkin {
  TopoDS_Solid solid{};
  // One face per surface.
  std::vector<TopoDS_Face> sides{};
  // The faces on the first and the last section, null at a point.
  std::array<TopoDS_Face, 2> caps{};

  // `points` says which ends are points. The parameters across each surface run from 0 to 1.
  static LoftSkin of(const std::vector<SideSurface> &surfaces, const std::array<bool, 2> &points);
};

} // namespace occara::shape
