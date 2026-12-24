#pragma once
#include "BRepBuilderAPI_Copy.hxx"
#include "BRepOffsetAPI_DraftAngle.hxx"
#include "geom.hpp"
#include "shape.hpp"
#include <memory>

namespace occara::shape {

enum class DraftStatus : uint8_t {
  Done = 0,
  // The surface of a face can't be tilted.
  Face = 1,
  // An edge between tilted faces can't be found.
  Edge = 2,
  // A corner between tilted faces can't be found.
  Vertex = 3,
};

// Faces of a solid tilted about a neutral plane.
struct FaceDraft {
  // The subshapes of the solid, which `image` maps without throwing.
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> subshapes;
  // Set when the solid lacked marks of its smooth edges, which the maker reads its chains from.
  std::shared_ptr<BRepBuilderAPI_Copy> marked;
  std::shared_ptr<BRepOffsetAPI_DraftAngle> maker;
  TopoDS_Shape result;
  DraftStatus status = DraftStatus::Done;
  // The subshape of the solid the maker stopped at.
  TopoDS_Shape problem;
  // The place in `faces` of the one whose chain the maker stopped on, -1 when it stopped later.
  int32_t stopped_on = -1;

  // Tilts `faces` and the faces running smoothly on from them to `angle` from `pull`,
  // about the plane across `pull` through `neutral`.
  static FaceDraft create(const Shape &solid, const ShapeList &faces,
                          const geom::Direction &pull, double angle,
                          const geom::Point &neutral);

  Shape shape() const;
  // What `sub` of the solid became, null for a shape that is not part of it.
  Shape image(const Shape &sub) const;

private:
  TopoDS_Shape input(const TopoDS_Shape &sub) const;
  bool stopped();
};

} // namespace occara::shape
