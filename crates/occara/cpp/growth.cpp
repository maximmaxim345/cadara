#include "shape.hpp"
#include <BRepBuilderAPI_Copy.hxx>
#include <BRepClass3d.hxx>
#include <BRepLib.hxx>
#include <BRepOffset_MakeOffset.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <Precision.hxx>
#include <ShapeFix_ShapeTolerance.hxx>
#include <TopExp.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <algorithm>
#include <memory>

namespace occara::shape {

namespace {
using ShapeMap = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

ShapeMap subshapes(const TopoDS_Shape &shape, TopAbs_ShapeEnum kind) {
  ShapeMap map;
  TopExp::MapShapes(shape, kind, map);
  return map;
}

// The only solid in `shape`, null when it holds none or more.
TopoDS_Shape only_solid(const TopoDS_Shape &shape) {
  const ShapeMap solids = subshapes(shape, TopAbs_SOLID);
  return solids.Extent() == 1 ? solids(1) : TopoDS_Shape();
}

// A solid with all its faces moved out by the same distance, sharp edges staying sharp. Its history modifies each
// face, edge and corner into the one it became.
class SolidGrowth : public BRepBuilderAPI_MakeShape {
  // How far in mm an edge or corner may lie beside its faces, beyond what it did in the solid,
  // and at most in all, as a share of the distance.
  static constexpr double MOST_LOOSENED = 0.01;
  static constexpr double MOST_LOOSE = 0.5;

public:
  SolidGrowth(const TopoDS_Shape &solid, double distance, bool cross_all) {
    TopExp::MapShapes(solid, sources);
    // The kernel raises tolerances of the solid it is given.
    copy.Perform(solid, true, false);
    offset.Initialize(copy.Shape(), distance, 1.e-4, BRepOffset_Skin, cross_all, false,
                      GeomAbs_Intersection);
    offset.MakeOffsetShape();
    if (!offset.IsDone() || offset.Shape().IsNull()) {
      return;
    }
    myShape = offset.Shape();
    // The kernel leaves some corners with tolerances of a tenth of a millimetre they don't need.
    ShapeFix_ShapeTolerance().LimitTolerance(myShape, 0.0, Precision::Confusion(), TopAbs_VERTEX);
    BRepLib::UpdateTolerances(myShape);
    // Between faces that meet at a few degrees it takes the edge for smooth and leaves its curve beside them.
    if (BRep_Tool::MaxTolerance(myShape, TopAbs_VERTEX) <=
        std::min(BRep_Tool::MaxTolerance(solid, TopAbs_VERTEX) + MOST_LOOSENED,
                 distance * MOST_LOOSE)) {
      Done();
    }
  }

  const NCollection_List<TopoDS_Shape> &
  Generated(const TopoDS_Shape &) override {
    myGenerated.Clear();
    return myGenerated;
  }

  const NCollection_List<TopoDS_Shape> &
  Modified(const TopoDS_Shape &sub) override {
    images.Clear();
    if (sources.Contains(sub)) {
      for (const TopoDS_Shape &image : offset.Generated(copy.ModifiedShape(sub))) {
        if (image.ShapeType() == sub.ShapeType()) {
          images.Append(image);
        }
      }
    }
    return images;
  }

  bool IsDeleted(const TopoDS_Shape &sub) override {
    return Modified(sub).IsEmpty();
  }

private:
  BRepBuilderAPI_Copy copy;
  BRepOffset_MakeOffset offset;
  ShapeMap sources;
  NCollection_List<TopoDS_Shape> images;
};
} // namespace

ShapeOperation ShapeOperation::grow(const Shape &solid, double distance, bool cross_all) {
  ShapeOperation op;
  op.maker = std::make_unique<SolidGrowth>(solid.shape, distance, cross_all);
  return op;
}

Shape Shape::without_hollows() const {
  const TopoDS_Shape solid = only_solid(shape);
  if (solid.IsNull() || subshapes(solid, TopAbs_SHELL).Extent() < 2) {
    return *this;
  }
  const TopoDS_Shell outer = BRepClass3d::OuterShell(TopoDS::Solid(solid));
  if (outer.IsNull()) {
    return *this;
  }
  TopoDS_Shape filled = solid.EmptyCopied();
  BRep_Builder().Add(filled, outer);
  return Shape{filled};
}

} // namespace occara::shape
