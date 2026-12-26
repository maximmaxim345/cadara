#include "shape.hpp"
#include "occara/src/ffi.rs.h"
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_Defeaturing.hxx>
#include <BRepBuilderAPI_Copy.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepClass3d.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepGProp.hxx>
#include <BRepLProp_SLProps.hxx>
#include <BRepLib.hxx>
#include <BRepOffset_MakeOffset.hxx>
#include <BRepTools.hxx>
#include <BRepTools_History.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <GProp_GProps.hxx>
#include <Message_ProgressIndicator.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <Precision.hxx>
#include <ShapeBuild_ReShape.hxx>
#include <ShapeFix_ShapeTolerance.hxx>
#include <ShapeUpgrade_ShapeDivideAngle.hxx>
#include <ShapeUpgrade_ShapeDivideClosed.hxx>
#include <ShapeUpgrade_UnifySameDomain.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <algorithm>
#include <cmath>
#include <memory>
#include <optional>

namespace occara::shape {

namespace {
// How exactly in mm the kernel joins the faces it moved, which also counts as closed.
constexpr double TOLERANCE = 1.e-4;

using ShapeMap = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

ShapeMap subshapes(const TopoDS_Shape &shape, TopAbs_ShapeEnum kind) {
  ShapeMap map;
  TopExp::MapShapes(shape, kind, map);
  return map;
}

// Lets the kernel ask whether to give up.
class StopIndicator : public Message_ProgressIndicator {
public:
  explicit StopIndicator(const StopCheck &stop) : stop(stop) {}
  bool UserBreak() override { return stop.stops(); }
  void Show(const Message_ProgressScope &, const bool) override {}

private:
  const StopCheck &stop;
};

double area(const TopoDS_Shape &shape) {
  GProp_GProps props;
  BRepGProp::SurfaceProperties(shape, props);
  return props.Mass();
}

double volume(const TopoDS_Shape &shape) {
  GProp_GProps props;
  BRepGProp::VolumeProperties(shape, props);
  return props.Mass();
}

// Also gives up on an offset whose shells can't make a solid larger than `before`. The kernel asks right before it
// checks how several shells lie in each other, which crashes on slivers thinner than it joins faces. The volume of an
// open shell says nothing, but the kernel leaves those out of that check.
class OffsetIndicator : public StopIndicator {
public:
  OffsetIndicator(const StopCheck &stop, const BRepOffset_MakeOffset &maker, double before)
      : StopIndicator(stop), maker(maker), before(before) {}
  bool UserBreak() override { return StopIndicator::UserBreak() || is_hopeless(); }

private:
  bool is_hopeless() const {
    if (maker.Shape().IsNull()) {
      return false;
    }
    const ShapeMap shells = subshapes(maker.Shape(), TopAbs_SHELL);
    if (shells.Extent() < 2) {
      return false;
    }
    double largest = 0.0;
    for (const TopoDS_Shape &shell : shells) {
      const double inside = std::abs(volume(shell));
      if (inside <= area(shell) * TOLERANCE) {
        return true;
      }
      largest = std::max(largest, inside);
    }
    return largest <= before;
  }

  const BRepOffset_MakeOffset &maker;
  double before;
};

// The radius of the tightest hollow of `face` where it is widest, nothing when some of the face isn't hollow.
std::optional<double> hollow_radius(const TopoDS_Face &face) {
  constexpr int STEPS = 4;
  const BRepAdaptor_Surface surface(face);
  if (surface.GetType() == GeomAbs_Plane) {
    return {};
  }
  double u[2], v[2];
  BRepTools::UVBounds(face, u[0], u[1], v[0], v[1]);
  std::optional<double> widest;
  for (int i = 0; i <= STEPS; i++) {
    for (int j = 0; j <= STEPS; j++) {
      BRepLProp_SLProps at(surface, u[0] + (u[1] - u[0]) * i / STEPS, v[0] + (v[1] - v[0]) * j / STEPS, 2,
                           Precision::Confusion());
      if (!at.IsCurvatureDefined()) {
        continue; // the tip of a cone
      }
      // The normal of a face points out of the solid, and a curvature towards it is positive.
      const double bend = face.Orientation() == TopAbs_REVERSED ? -at.MinCurvature() : at.MaxCurvature();
      if (bend <= 1.0 / Precision::Infinite()) {
        return {};
      }
      widest = std::max(widest.value_or(0.0), 1.0 / bend);
    }
  }
  return widest;
}

// The round holes and inner roundings of `solid` that growing by `distance` closes, with the floors of the holes, flat
// or the tip of a drill.
ShapeMap closing_faces(const TopoDS_Shape &solid, double distance) {
  ShapeMap closing;
  const ShapeMap faces = subshapes(solid, TopAbs_FACE);
  for (const TopoDS_Shape &face : faces) {
    if (hollow_radius(TopoDS::Face(face)).value_or(distance * 2.0) <= distance + TOLERANCE) {
      closing.Add(face);
    }
  }
  if (closing.IsEmpty()) {
    return closing;
  }
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces_of;
  TopExp::MapShapesAndAncestors(solid, TopAbs_EDGE, TopAbs_FACE, faces_of);
  const auto is_wide = [&](const TopoDS_Shape &edge) {
    if (BRep_Tool::Degenerated(TopoDS::Edge(edge))) {
      return false;
    }
    const BRepAdaptor_Curve curve(TopoDS::Edge(edge));
    return curve.GetType() == GeomAbs_Circle && curve.Circle().Radius() > distance + TOLERANCE;
  };
  // A bump or the end of a post has such a rim too, but bulges out. A pocket wider than the distance stays open and
  // keeps its bottom, also when the rounding between bottom and wall closes.
  const auto is_floor = [&](const TopoDS_Shape &face) {
    if (BRepAdaptor_Surface(TopoDS::Face(face)).GetType() != GeomAbs_Plane && !hollow_radius(TopoDS::Face(face))) {
      return false;
    }
    for (const TopoDS_Shape &edge : subshapes(face, TopAbs_EDGE)) {
      // A tip has a point, and a seam where it closes on itself.
      if (BRep_Tool::Degenerated(TopoDS::Edge(edge)) || BRep_Tool::IsClosed(TopoDS::Edge(edge), TopoDS::Face(face))) {
        continue;
      }
      const BRepAdaptor_Curve curve(TopoDS::Edge(edge));
      if (curve.GetType() != GeomAbs_Circle || is_wide(edge)) {
        return false;
      }
      for (const TopoDS_Shape &beside : faces_of.FindFromKey(edge)) {
        if (beside.IsSame(face)) {
          continue;
        }
        const ShapeMap rims = subshapes(beside, TopAbs_EDGE);
        if (!closing.Contains(beside) || std::any_of(rims.cbegin(), rims.cend(), is_wide)) {
          return false;
        }
      }
    }
    return true;
  };
  ShapeMap floors;
  for (const TopoDS_Shape &face : faces) {
    if (!closing.Contains(face) && is_floor(face)) {
      floors.Add(face);
    }
  }
  for (const TopoDS_Shape &floor : floors) {
    closing.Add(floor);
  }
  return closing;
}

// The only solid in `shape`, null when it holds none or more.
TopoDS_Shape only_solid(const TopoDS_Shape &shape) {
  const ShapeMap solids = subshapes(shape, TopAbs_SOLID);
  return solids.Extent() == 1 ? solids(1) : TopoDS_Shape();
}

// A solid with all its faces moved out by the same distance, or only some of them, sharp edges staying sharp. Its
// history modifies each face, edge and corner into the one it became.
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
  SolidGrowth(const TopoDS_Shape &solid, double distance, const Growth &how, const StopCheck &stop)
      : history(new BRepTools_History), since_filled(new BRepTools_History), prepared(solid) {
    TopExp::MapShapes(solid, sources);
    if (how.without_closing && !remove_closing(distance, stop)) {
      return;
    }
    const ShapeMap between = edges_between_faces(prepared);
    if (how.split_round && !split_round()) {
      return;
    }
    if (!offset(distance, how.cross_all, nullptr, &stop) || (how.split_round && !join_split(between))) {
      return;
    }
    if (keeps_corners(solid, distance)) {
      Done();
    }
  }

  // Moves only `faces`, with the round ones in pieces meanwhile.
  SolidGrowth(const TopoDS_Shape &solid, const ShapeList &faces, double distance)
      : history(new BRepTools_History), since_filled(new BRepTools_History), prepared(solid) {
    TopExp::MapShapes(solid, sources);
    const ShapeMap between = edges_between_faces(prepared);
    if (split_round() && offset(distance, false, &faces, nullptr) && join_split(between)) {
      TopExp::MapShapes(myShape, made);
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
    if (sources.Contains(sub) && BRepTools_History::IsSupportedType(sub)) {
      for (const TopoDS_Shape &image : history->Modified(sub)) {
        // The history of a split can turn a face around.
        const int at = made.FindIndex(image);
        images.Append(at > 0 ? made(at) : image);
      }
    }
    return images;
  }

  bool IsDeleted(const TopoDS_Shape &sub) override {
    return Modified(sub).IsEmpty();
  }

private:
  // Fills what closes anyway, which the kernel would turn inside out. `false` when there is nothing or it can't.
  bool remove_closing(double distance, const StopCheck &stop) {
    const ShapeMap closing = closing_faces(prepared, distance);
    if (closing.IsEmpty()) {
      return false;
    }
    double most = 0.0;
    BRepAlgoAPI_Defeaturing removal;
    removal.SetShape(prepared);
    for (const TopoDS_Shape &face : closing) {
      removal.AddFaceToRemove(face);
      most += area(face) * distance;
    }
    const occ::handle<StopIndicator> indicator = new StopIndicator(stop);
    removal.Build(indicator->Start());
    if (!removal.IsDone()) {
      return false;
    }
    for (const TopoDS_Shape &face : closing) {
      if (!removal.IsDeleted(face)) {
        return false;
      }
    }
    const TopoDS_Shape filled = only_solid(removal.Shape());
    // A hole fills and the material in an inner corner goes, neither farther from the removed faces than the distance.
    // Where a face beside them opens outward more goes than that, so the room it leaves is measured in the end.
    if (filled.IsNull() || std::abs(volume(filled) - volume(prepared)) > most) {
      return false;
    }
    history->Merge(removal.History());
    prepared = filled;
    return true;
  }

  // Splits every face that closes on itself or spans more than half a turn. The kernel loses its way where another
  // face crosses the line at which such a face starts.
  bool split_round() {
    ShapeUpgrade_ShapeDivideClosed closed(prepared);
    closed.SetNbSplitPoints(1);
    const bool any = divide(closed);
    ShapeUpgrade_ShapeDivideAngle wide(M_PI + Precision::Angular() * 1e3, prepared);
    return divide(wide) || any;
  }

  bool divide(ShapeUpgrade_ShapeDivide &divide) {
    if (!divide.Perform()) {
      return false;
    }
    const TopoDS_Shape split = only_solid(divide.Result());
    if (split.IsNull() || !has_all_curves(split)) {
      return false;
    }
    add_history(divide.GetContext()->History());
    prepared = split;
    return true;
  }

  // Whether every edge has its curve on each of its faces. Splitting loses some, and the kernel crashes on an offset
  // of a face that lacks one.
  static bool has_all_curves(const TopoDS_Shape &solid) {
    for (const TopoDS_Shape &face : subshapes(solid, TopAbs_FACE)) {
      for (const TopoDS_Shape &edge : subshapes(face, TopAbs_EDGE)) {
        double first, last;
        if (BRep_Tool::CurveOnSurface(TopoDS::Edge(edge), TopoDS::Face(face), first, last).IsNull()) {
          return false;
        }
      }
    }
    return true;
  }

  // Moves all faces, or only what became of those in `picked`. A move of some can make the solid smaller, which
  // `stop` would give up on.
  bool offset(double distance, bool cross_all, const ShapeList *picked, const StopCheck *stop) {
    // The kernel raises tolerances of the solid it is given.
    BRepBuilderAPI_Copy copy(prepared, true, false);
    BRepOffset_MakeOffset maker;
    maker.Initialize(copy.Shape(), picked == nullptr ? distance : 0.0, TOLERANCE, BRepOffset_Skin, cross_all, false,
                     GeomAbs_Intersection);
    if (picked != nullptr) {
      for (const auto &face : picked->shapes) {
        if (!history->IsRemoved(face.shape) && history->Modified(face.shape).IsEmpty()) {
          maker.SetOffsetOnFace(TopoDS::Face(copy.ModifiedShape(face.shape)), distance);
        }
        for (const TopoDS_Shape &piece : history->Modified(face.shape)) {
          maker.SetOffsetOnFace(TopoDS::Face(copy.ModifiedShape(piece)), distance);
        }
      }
    }
    if (stop == nullptr) {
      maker.MakeOffsetShape();
    } else {
      const occ::handle<StopIndicator> indicator = new OffsetIndicator(*stop, maker, volume(prepared));
      maker.MakeOffsetShape(indicator->Start());
    }
    if (!maker.IsDone() || maker.Shape().IsNull()) {
      return false;
    }
    myShape = maker.Shape();
    const occ::handle<BRepTools_History> moved = new BRepTools_History;
    for (const TopoDS_Shape &sub : subshapes_of_all_kinds(prepared)) {
      bool kept = false;
      for (const TopoDS_Shape &image : maker.Generated(copy.ModifiedShape(sub))) {
        if (image.ShapeType() == sub.ShapeType()) {
          moved->AddModified(sub, image);
          kept = true;
        }
      }
      if (!kept) {
        moved->Remove(sub);
      }
    }
    add_history(moved);
    return true;
  }

  void add_history(const occ::handle<BRepTools_History> &step) {
    history->Merge(step);
    since_filled->Merge(step);
  }

  // Joins what `split_round` split, but no faces that meet at what became of an edge in `between`.
  bool join_split(const ShapeMap &between) {
    ShapeUpgrade_UnifySameDomain join(myShape, true, true, false);
    for (const TopoDS_Shape &edge : between) {
      for (const TopoDS_Shape &image : since_filled->Modified(edge)) {
        join.KeepShape(image);
      }
    }
    join.Build();
    if (join.Shape().IsNull()) {
      return false;
    }
    history->Merge(join.History());
    myShape = join.Shape();
    return true;
  }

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

  // The edges of `solid` where two faces meet, not those where one closes on itself.
  static ShapeMap edges_between_faces(const TopoDS_Shape &solid) {
    NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces_of;
    TopExp::MapShapesAndUniqueAncestors(solid, TopAbs_EDGE, TopAbs_FACE, faces_of);
    ShapeMap between;
    for (int i = 1; i <= faces_of.Extent(); i++) {
      if (faces_of(i).Extent() > 1) {
        between.Add(faces_of.FindKey(i));
      }
    }
    return between;
  }

  static ShapeMap subshapes_of_all_kinds(const TopoDS_Shape &shape) {
    ShapeMap map;
    for (const TopAbs_ShapeEnum kind : {TopAbs_FACE, TopAbs_EDGE, TopAbs_VERTEX}) {
      TopExp::MapShapes(shape, kind, map);
    }
    return map;
  }

  occ::handle<BRepTools_History> history;
  // From the solid after `remove_closing`, whose edges `history` knows by what they were before.
  occ::handle<BRepTools_History> since_filled;
  TopoDS_Shape prepared;
  ShapeMap sources;
  // The parts of the result as they lie in it, when only some faces moved.
  ShapeMap made;
  NCollection_List<TopoDS_Shape> images;
};
} // namespace

ShapeOperation ShapeOperation::grow(const Shape &solid, double distance, const Growth &how, const StopCheck &stop) {
  ShapeOperation op;
  op.maker = std::make_unique<SolidGrowth>(solid.shape, distance, how, stop);
  return op;
}

ShapeOperation ShapeOperation::offset_split(const Shape &solid, const ShapeList &faces, double distance) {
  ShapeOperation op;
  op.maker = std::make_unique<SolidGrowth>(solid.shape, faces, distance);
  return op;
}

double Shape::shell_distance(const Shape &other) const {
  const auto shells = [](const TopoDS_Shape &shape) {
    TopoDS_Compound all;
    BRep_Builder().MakeCompound(all);
    for (const TopoDS_Shape &shell : subshapes(shape, TopAbs_SHELL)) {
      BRep_Builder().Add(all, shell);
    }
    return all;
  };
  const BRepExtrema_DistShapeShape between(shells(shape), shells(other.shape));
  if (!between.IsDone()) {
    throw Standard_Failure("no distance between the shells");
  }
  return between.Value();
}

bool Shape::closes_by(double distance) const {
  return !closing_faces(shape, distance).IsEmpty();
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
