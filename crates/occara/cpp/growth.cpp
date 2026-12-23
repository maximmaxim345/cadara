#include "shape.hpp"
#include <BRepAdaptor_Curve.hxx>
#include <BRepBuilderAPI_Copy.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepClass3d.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepLib.hxx>
#include <BRepOffset_MakeOffset.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <NCollection_IndexedDataMap.hxx>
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
  // The same for one measured to keep at least this share of the distance from the solid.
  static constexpr double MOST_MEASURED = 0.05;
  static constexpr double MOST_MEASURED_SHARE = 0.1;
  static constexpr double LEAST_KEPT = 0.99;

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
    if (keeps_corners(solid, distance)) {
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
  // Whether the corners and edges lie close enough to their faces.
  bool keeps_corners(const TopoDS_Shape &solid, double distance) {
    // The kernel leaves some corners with tolerances of a tenth of a millimetre they don't need.
    ShapeFix_ShapeTolerance().LimitTolerance(myShape, 0.0, Precision::Confusion(), TopAbs_VERTEX);
    BRepLib::UpdateTolerances(myShape);
    const double before = BRep_Tool::MaxTolerance(solid, TopAbs_VERTEX);
    const double most = std::min(before + MOST_LOOSENED, distance * MOST_LOOSE);
    // Between faces that meet at a few degrees the kernel misplaces a corner along their edge, or takes the edge for
    // smooth and leaves its curve beside them. The first is harmless, so what lies there is measured. That proves the
    // room it leaves, not that the corner is exact: how far it lies too far out is bounded by its tolerance only.
    const double most_measured = std::min(MOST_MEASURED, distance * MOST_MEASURED_SHARE);
    NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> edges_at;
    TopExp::MapShapesAndAncestors(myShape, TopAbs_VERTEX, TopAbs_EDGE, edges_at);
    const auto keeps = [&](const gp_Pnt &at) {
      const BRepExtrema_DistShapeShape to(BRepBuilderAPI_MakeVertex(at).Vertex(), solid);
      return to.IsDone() && to.Value() >= distance * LEAST_KEPT;
    };
    for (int i = 1; i <= edges_at.Extent(); i++) {
      const TopoDS_Vertex corner = TopoDS::Vertex(edges_at.FindKey(i));
      const double loose = BRep_Tool::Tolerance(corner);
      if (loose <= most) {
        continue;
      }
      const gp_Pnt middle = BRep_Tool::Pnt(corner);
      if (loose > most_measured || !keeps(middle)) {
        return false;
      }
      for (const TopoDS_Shape &shape : edges_at(i)) {
        const TopoDS_Edge edge = TopoDS::Edge(shape);
        if (BRep_Tool::Degenerated(edge)) {
          continue;
        }
        const BRepAdaptor_Curve curve(edge);
        const double ends[2] = {curve.FirstParameter(), curve.LastParameter()};
        const auto beside = [&](double parameter, double reach) {
          const gp_Pnt at = curve.Value(std::clamp(parameter, ends[0], ends[1]));
          return at.Distance(middle) > reach || keeps(at);
        };
        constexpr int POINTS = 8;
        for (const double end : ends) {
          const double speed = std::max(curve.DN(end, 1).Magnitude(), Precision::Confusion());
          for (int k = 0; k <= POINTS; k++) {
            const double along = loose * k / POINTS / speed;
            if (!beside(end == ends[0] ? end + along : end - along, loose)) {
              return false;
            }
          }
        }
        // An edge this loose itself may lie beside its faces anywhere.
        for (int k = 0; BRep_Tool::Tolerance(edge) > most && k <= POINTS * 4; k++) {
          if (!beside(ends[0] + (ends[1] - ends[0]) * k / (POINTS * 4), Precision::Infinite())) {
            return false;
          }
        }
      }
    }
    return true;
  }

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
