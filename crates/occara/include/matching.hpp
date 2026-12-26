#pragma once
#include "shape.hpp"
#include <vector>

namespace occara::shape {

// The subshapes of two shapes that lie in the same place, as flattened pairs of their positions
// in the iterators of their kind.
struct Matches {
  std::vector<size_t> faces;
  std::vector<size_t> edges;
  std::vector<size_t> vertices;

  // Pairs only what lies within `tolerance` of exactly one subshape of the other shape. Edges
  // whose ends moved pair by the two faces they lie between.
  static Matches between(const Shape &before, const Shape &after,
                         double tolerance);
};

} // namespace occara::shape
