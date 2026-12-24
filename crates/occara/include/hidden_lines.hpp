#pragma once
#include "shape.hpp"
#include <cstdint>
#include <vector>

namespace occara::shape {

// The lines the kernel's own hidden line routine draws, as polylines on the sheet.
struct HiddenLines {
  std::vector<double> points;       // x, y per point, x to the right and y up
  std::vector<std::size_t> starts;  // per line: first point
  std::vector<std::size_t> counts;  // per line: number of points
  std::vector<std::uint8_t> kinds;  // per line: 0 sharp, 1 smooth, 2 seam or curvature continuous, 3 outline
  std::vector<std::uint8_t> hidden; // per line: 1 when hidden

  // `right` and `up` are unit vectors, the viewer sits along right x up.
  static HiddenLines of(const Shape &shape, const double *right, const double *up, double deflection);
};

} // namespace occara::shape
