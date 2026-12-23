#pragma once
#include "NCollection_DataMap.hxx"
#include "TopTools_ShapeMapHasher.hxx"
#include "TopoDS_Shape.hxx"
#include "shape.hpp"

namespace occara::shape {

// `solid` with its flat faces on planes and the straight edges between two of them on lines.
struct FlatSides {
  using Swaps = NCollection_DataMap<TopoDS_Shape, TopoDS_Shape, TopTools_ShapeMapHasher>;

  TopoDS_Shape result;
  // What stands for each face and edge that changed, a null shape for an edge that is gone.
  Swaps swaps;

  static FlatSides of(const Shape &solid);

  Shape shape() const;
  ShapeList modified(const Shape &sub) const;
  bool is_deleted(const Shape &sub) const;
};

} // namespace occara::shape
