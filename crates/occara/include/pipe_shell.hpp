#pragma once
#include "BRepAlgoAPI_Cut.hxx"
#include "BRepOffsetAPI_MakePipeShell.hxx"
#include "geom.hpp"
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

// A pipe shell sweep or loft: one solid pipe per profile wire, the inner wires' pipes cut away.
struct PipeShell {
  std::vector<std::shared_ptr<BRepOffsetAPI_MakePipeShell>> pipes;
  std::shared_ptr<BRepAlgoAPI_Cut> cut;
  TopoDS_Shape result;
  PipeShellStatus status = PipeShellStatus::Failed;
  // Loft sections were added from the spine's end, so the caps swap.
  bool reversed = false;

  // Sweeps the face along the spine, turned by `twist` unless `parallel`, grown at `taper`.
  static PipeShell sweep(const Face &profile, const Wire &spine, bool parallel,
                         double twist, double taper);
  // Sweeps the face along the spine turned toward the guide, scaled by it when `scale` is set, from
  // the end of the spine at the face for `from_profile` and else from the spine's start.
  static PipeShell guided(const Face &profile, const Wire &spine,
                          const Wire &guide, bool scale, bool from_profile);
  // Sweeps the face along a right handed helix of `turns` turns about `axis`, starting
  // `radius` from it toward `start`, keeping the face's angle to the axis.
  static PipeShell coil(const Face &profile, const geom::Axis &axis,
                        const geom::Direction &start, double radius,
                        double pitch, double turns);
  // Skins the closed section wires, in order, along the spine.
  static PipeShell loft(const ShapeList &sections, const Wire &spine);

  Shape shape() const;
  // Faces of the result swept from an edge of a profile or section wire.
  ShapeList generated(const Shape &profile_sub) const;
  Shape first_shape() const;
  Shape last_shape() const;
};

// How the end of a spine lies to a point.
struct SpineEnd {
  // How far the spine runs on past the place nearest to the point, 0 where it ends there or stops short.
  double past = 0.0;
  // The point moved along the spine's direction there, level with the end.
  gp_Pnt level{};

  // Takes the end nearest along `spine`.
  static SpineEnd by(const TopoDS_Wire &spine, const gp_Pnt &point);
};

} // namespace occara::shape
