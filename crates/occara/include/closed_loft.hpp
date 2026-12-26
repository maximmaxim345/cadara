#pragma once
#include "shape.hpp"
#include <vector>

namespace occara::shape {

// A ring through closed planar section wires, smooth where the last one meets the first.
struct ClosedLoft {
  TopoDS_Shape result;
  // The edges of the sections, each with the faces of the ring that run through it.
  NCollection_DataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces{};

  static ClosedLoft through(const ShapeList &sections);

  Shape shape() const;
  // Faces of the ring that run through an edge of a section wire.
  ShapeList generated(const Shape &section_sub) const;
};

} // namespace occara::shape
