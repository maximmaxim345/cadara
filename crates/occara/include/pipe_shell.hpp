#pragma once
#include "BRepAlgoAPI_Cut.hxx"
#include "BRepOffsetAPI_MakePipeShell.hxx"
#include "shape.hpp"
#include <memory>
#include <vector>

namespace occara::shape {

enum class PipeShellStatus : uint8_t {
  Done = 0,
  Failed = 1,
  // A taper shrinks the profile to nothing before the spine ends.
  TaperVanishes = 2,
  // Twist and taper need a spine with two ends.
  ClosedSpine = 3,
};

// A sweep or loft along a spine with OCCT's pipe shell: one pipe per profile
// wire, made solid, with the pipes of the inner wires cut away.
struct PipeShell {
  std::vector<std::shared_ptr<BRepOffsetAPI_MakePipeShell>> pipes;
  std::shared_ptr<BRepAlgoAPI_Cut> cut;
  TopoDS_Shape result;
  PipeShellStatus status = PipeShellStatus::Failed;
  // Loft sections were added from the spine's end, so the caps swap.
  bool reversed = false;

  // Sweeps the face along the spine. `parallel` keeps the profile's
  // orientation, else it stays perpendicular to the spine and turns by
  // `twist` radians about it. `taper` grows the profile at that angle.
  static PipeShell sweep(const Face &profile, const Wire &spine, bool parallel,
                         Standard_Real twist, Standard_Real taper);
  // Sweeps the face along the spine, turned toward the guide, and scaled by
  // the guide's distance from the spine when `scale` is set.
  static PipeShell guided(const Face &profile, const Wire &spine,
                          const Wire &guide, bool scale);
  // Skins the closed section wires, in order, along the spine.
  static PipeShell loft(const ShapeList &sections, const Wire &spine);

  Shape shape() const;
  // Faces of the result swept from an edge of a profile or section wire.
  ShapeList generated(const Shape &profile_sub) const;
  Shape first_shape() const;
  Shape last_shape() const;
};

} // namespace occara::shape
