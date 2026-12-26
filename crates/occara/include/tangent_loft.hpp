#pragma once
#include "shape.hpp"
#include "side_slopes.hpp"
#include <array>

namespace occara::shape {

// An open loft that goes on from the faces of a body beside its first section, its last or both.
struct TangentLoft {
  // What keeps an end from going on from the faces beside it.
  std::array<SideFaces::Problem, 2> problems{};
  // Whether an edge of an end had two faces to go on from.
  std::array<bool, 2> unclear{};
  // Whether a side runs back over itself, which leaves the loft without a shape, and the weights that end it. 0 is for
  // an end whose weight can stay, and for both when no weight helps.
  bool folded = false;
  std::array<double, 2> lighter{};
  TopoDS_Shape result{};
  // The faces on the first and the last section, null at a point.
  std::array<TopoDS_Shape, 2> caps{};
  // The edges of the sections, each with the sides of the loft that run through it.
  NCollection_DataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces{};

  // `sections` are flat closed wires, the first or the last one may be a vertex. A weight of 0 leaves an end free,
  // which a vertex always is. A loft that `cuts` goes into `body` where one that adds goes out of it.
  static TangentLoft through(const ShapeList &sections, const Shape &body, double start_weight, double end_weight,
                             bool cuts);

  // 0 when the end came out, 1 when an edge has no face beside it and 2 when a face lies too flat.
  uint8_t problem(bool end) const { return static_cast<uint8_t>(problems[end ? 1 : 0]); }
  bool is_unclear(bool end) const { return unclear[end ? 1 : 0]; }
  bool is_folded() const { return folded; }
  double lighter_weight(bool end) const { return lighter[end ? 1 : 0]; }
  Shape shape() const { return Shape{result}; }
  Shape cap(bool end) const { return Shape{caps[end ? 1 : 0]}; }
  ShapeList generated(const Shape &section_sub) const;
};

} // namespace occara::shape
