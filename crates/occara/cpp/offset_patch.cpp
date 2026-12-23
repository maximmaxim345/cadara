#include "shape.hpp"

#include <BRepOffset_MakeOffset.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <GeomAPI_ProjectPointOnCurve.hxx>
#include <Geom2d_Curve.hxx>
#include <GeomAdaptor_Surface.hxx>
#include <GeomProjLib.hxx>
#include <Geom_Curve.hxx>
#include <Geom_Surface.hxx>
#include <Precision.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Iterator.hxx>
#include <algorithm>
#include <cmath>
#include <memory>
#include <utility>
#include <vector>

namespace occara::shape {

namespace {
// How far a new edge may run beside a face it bounds, or end beside a corner that stays.
constexpr double ON = 1.e-5;

using ShapeSet = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;

[[noreturn]] void refuse(const char *why) { throw StdFail_NotDone(why); }

bool shares(const TopoDS_Shape &shape, TopAbs_ShapeEnum type, const ShapeSet &with) {
  for (TopExp_Explorer it(shape, type); it.More(); it.Next()) {
    if (with.Contains(it.Current())) {
      return true;
    }
  }
  return false;
}

// The curve of `edge` in space. An edge of an imported body can have only its curves on the faces.
occ::handle<Geom_Curve> curve_of(const TopoDS_Edge &edge, double &from, double &to) {
  occ::handle<Geom_Curve> curve = BRep_Tool::Curve(edge, from, to);
  if (curve.IsNull()) {
    refuse("an edge has no curve in space");
  }
  return curve;
}

// Moves faces along their normals like the kernel's offset of the whole solid, but shows the kernel only those faces and
// the ones that touch them. It moves every face it sees, the others by 0, and fails when one of them does not come
// back. Everything a moved face does not touch stays the object it was.
class PatchOffset : public BRepBuilderAPI_MakeShape {
public:
  PatchOffset(const TopoDS_Shape &solid, const ShapeList &picked, double distance) : solid(solid), distance(distance) {
    for (const auto &face : picked.shapes) {
      moved.Add(face.shape);
      TopExp::MapShapes(face.shape, TopAbs_VERTEX, corners);
    }
  }

  void Build(const Message_ProgressRange & = Message_ProgressRange()) override {
    if (IsDone()) {
      return;
    }
    std::vector<TopoDS_Shape> patch;
    int count = 0;
    for (TopExp_Explorer it(solid, TopAbs_FACE); it.More(); it.Next(), ++count) {
      if (moved.Contains(it.Current()) || shares(it.Current(), TopAbs_VERTEX, corners)) {
        patch.push_back(it.Current());
      }
    }
    if (static_cast<int>(patch.size()) == count) {
      refuse("the moved faces touch every other face");
    }
    while (!patch.empty()) {
      offset_part(patch);
    }
    myShape = rebuilt(solid);
    Done();
  }

  const NCollection_List<TopoDS_Shape> &Generated(const TopoDS_Shape &) override {
    myGenerated.Clear();
    return myGenerated;
  }

  const NCollection_List<TopoDS_Shape> &Modified(const TopoDS_Shape &sub) override {
    images.Clear();
    if (const TopoDS_Shape *image = made.Seek(sub)) {
      images.Append(image->Oriented(TopAbs::Compose(image->Orientation(), sub.Orientation())));
    }
    return images;
  }

  bool IsDeleted(const TopoDS_Shape &sub) override { return !made.IsBound(sub); }

private:
  // Takes the faces that hang together with the last one out of `patch` and moves them.
  void offset_part(std::vector<TopoDS_Shape> &patch) {
    std::vector<TopoDS_Shape> part = {patch.back()};
    patch.pop_back();
    ShapeSet edges;
    for (size_t next = 0; next < part.size(); ++next) {
      TopExp::MapShapes(part[next], TopAbs_EDGE, edges);
      const auto beside = std::stable_partition(patch.begin(), patch.end(), [&](const TopoDS_Shape &face) {
        return !shares(face, TopAbs_EDGE, edges);
      });
      part.insert(part.end(), beside, patch.end());
      patch.erase(beside, patch.end());
    }
    TopoDS_Shell shell;
    builder.MakeShell(shell);
    for (const TopoDS_Shape &face : part) {
      builder.Add(shell, face);
    }
    BRepOffset_MakeOffset offset;
    offset.Initialize(shell, 0.0, 1.e-4, BRepOffset_Skin, false, false, GeomAbs_Intersection);
    for (const TopoDS_Shape &face : part) {
      if (moved.Contains(face)) {
        offset.SetOffsetOnFace(TopoDS::Face(face), distance);
      }
    }
    offset.MakeOffsetShape();
    if (!offset.IsDone() || offset.Shape().IsNull()) {
      refuse("the faces around the moved ones do not follow");
    }
    for (int i = 1; i <= edges.Extent(); ++i) {
      if (shares(edges(i), TopAbs_VERTEX, corners)) {
        take_edge(TopoDS::Edge(edges(i).Oriented(TopAbs_FORWARD)), TopoDS::Edge(image_of(offset, edges(i))));
      }
    }
    bind_corners();
    for (const TopoDS_Shape &face : part) {
      const TopoDS_Face image = TopoDS::Face(image_of(offset, face));
      if (moved.Contains(face)) {
        made.Bind(face, image);
      } else {
        take_neighbor(TopoDS::Face(face), image);
      }
    }
  }

  static TopoDS_Shape image_of(BRepOffset_MakeOffset &offset, const TopoDS_Shape &sub) {
    TopoDS_Shape found;
    for (const TopoDS_Shape &image : offset.Generated(sub)) {
      if (image.ShapeType() != sub.ShapeType()) {
        continue;
      }
      if (!found.IsNull()) {
        refuse("a face or an edge would split");
      }
      found = image;
    }
    if (found.IsNull()) {
      refuse("a face or an edge would vanish");
    }
    return found.Oriented(TopAbs_FORWARD);
  }

  // Binds what `edge` with a corner of a moved face became. An end elsewhere keeps the corner it has.
  void take_edge(const TopoDS_Edge &edge, const TopoDS_Edge &image) {
    if (image.IsPartner(edge)) {
      refuse("the kernel kept an edge of a moved face");
    }
    TopoDS_Edge result = image;
    TopoDS_Vertex ends[2];
    TopExp::Vertices(edge, ends[0], ends[1]);
    TopoDS_Vertex now[2];
    TopExp::Vertices(image, now[0], now[1]);
    if (ends[0].IsNull() || ends[1].IsNull() || now[0].IsNull() || now[1].IsNull()) {
      refuse("an edge has no ends");
    }
    if (!BRep_Tool::Degenerated(image)) {
      double from = 0.0, to = 0.0;
      curve_of(image, from, to);
    }
    const bool back = runs_back(edge, image);
    if (back) {
      std::swap(now[0], now[1]);
    }
    if (!corners.Contains(ends[0]) || !corners.Contains(ends[1])) {
      const int stays = corners.Contains(ends[0]) ? 1 : 0;
      double range[2];
      const occ::handle<Geom_Curve> curve = curve_of(image, range[0], range[1]);
      const gp_Pnt end = BRep_Tool::Pnt(ends[stays]);
      const GeomAPI_ProjectPointOnCurve foot(end, curve);
      const int side = back ? 1 - stays : stays;
      if (curve->Value(range[side]).Distance(end) > Precision::Confusion() && foot.NbPoints() > 0) {
        const double at = foot.LowerDistanceParameter();
        const double period = curve->IsPeriodic() ? curve->Period() : 0.0;
        range[side] = period > 0.0 ? at + period * std::round((range[side] - at) / period) : at;
      }
      if (range[0] >= range[1] || curve->Value(range[side]).Distance(end) > std::max(ON, BRep_Tool::Tolerance(ends[stays]))) {
        refuse("an edge left the corner it ends in");
      }
      now[stays] = ends[stays];
      result = TopoDS::Edge(image.EmptyCopied().Oriented(TopAbs_FORWARD));
      builder.Add(result, now[back ? 1 : 0].Oriented(TopAbs_FORWARD));
      builder.Add(result, now[back ? 0 : 1].Oriented(TopAbs_REVERSED));
      builder.Range(result, range[0], range[1]);
    }
    for (int i = 0; i < 2; ++i) {
      if (corners.Contains(ends[i])) {
        ends_now.emplace_back(ends[i], now[i].Oriented(TopAbs_FORWARD));
      }
    }
    kernel_edges.Bind(edge, image);
    made.Bind(edge, result.Oriented(back ? TopAbs_REVERSED : TopAbs_FORWARD));
  }

  // Whether `image` runs against `edge`, told in the middle of the edge.
  static bool runs_back(const TopoDS_Edge &edge, const TopoDS_Edge &image) {
    // An edge without length bounds only the moved face it closes, which keeps the kernel's own edges.
    if (BRep_Tool::Degenerated(edge) || BRep_Tool::Degenerated(image)) {
      return false;
    }
    double from = 0.0, to = 0.0;
    const occ::handle<Geom_Curve> curve = curve_of(edge, from, to);
    gp_Pnt middle, at;
    gp_Vec along, now;
    curve->D1((from + to) / 2.0, middle, along);
    const occ::handle<Geom_Curve> moved = curve_of(image, from, to);
    const GeomAPI_ProjectPointOnCurve foot(middle, moved);
    moved->D1(foot.NbPoints() > 0 ? foot.LowerDistanceParameter() : (from + to) / 2.0, at, now);
    return along.Dot(now) < 0.0;
  }

  // Binds the corner nearest to each new one. Where edges became one, the corners between them are gone.
  void bind_corners() {
    for (const auto &[corner, now] : ends_now) {
      const gp_Pnt at = BRep_Tool::Pnt(TopoDS::Vertex(now));
      const bool nearest = std::none_of(ends_now.begin(), ends_now.end(), [&](const auto &other) {
        return other.second.IsSame(now) && BRep_Tool::Pnt(TopoDS::Vertex(other.first)).Distance(at) <
                                               BRep_Tool::Pnt(TopoDS::Vertex(corner)).Distance(at);
      });
      if (nearest) {
        made.Bind(corner, now);
      }
    }
    ends_now.clear();
  }

  // Binds `face` cut along its new edges, its surface and other edges as they were.
  void take_neighbor(const TopoDS_Face &face, const TopoDS_Face &image) {
    ShapeSet before, now, cuts, old;
    TopExp::MapShapes(face, TopAbs_EDGE, before);
    TopExp::MapShapes(image, TopAbs_EDGE, now);
    TopLoc_Location location;
    const occ::handle<Geom_Surface> surface = BRep_Tool::Surface(face, location);
    for (int i = 1; i <= before.Extent(); ++i) {
      const TopoDS_Shape *kernel = kernel_edges.Seek(before(i));
      if (kernel == nullptr) {
        continue;
      }
      old.Add(before(i));
      if (!now.Contains(*kernel)) {
        refuse("a face around the moved ones would lose an edge");
      }
      if (!cuts.Contains(*kernel)) {
        cuts.Add(*kernel);
        put_on_face(TopoDS::Edge(*kernel), TopoDS::Face(image), TopoDS::Edge(made.Find(before(i))), surface, location);
      }
    }
    if (now.Extent() - cuts.Extent() != before.Extent() - old.Extent()) {
      refuse("a face around the moved ones would get other edges");
    }
    TopoDS_Face result;
    builder.MakeFace(result, surface, location, BRep_Tool::Tolerance(face));
    for (TopoDS_Iterator wire(face.Oriented(TopAbs_FORWARD)); wire.More(); wire.Next()) {
      TopoDS_Shape cut = wire.Value().EmptyCopied().Oriented(TopAbs_FORWARD);
      std::vector<TopoDS_Shape> added;
      for (TopoDS_Iterator it(wire.Value().Oriented(TopAbs_FORWARD)); it.More(); it.Next()) {
        const TopoDS_Shape edge = rebuilt(it.Value());
        const bool known = std::any_of(added.begin(), added.end(), [&](const auto &e) { return e.IsEqual(edge); });
        if (!known) {
          builder.Add(cut, edge);
          added.push_back(edge);
        }
      }
      cut.Closed(wire.Value().Closed());
      builder.Add(result, cut.Oriented(wire.Value().Orientation()));
    }
    made.Bind(face, result);
  }

  // Gives `result` its curve on `surface`, the one the kernel made on its copy of it.
  void put_on_face(const TopoDS_Edge &kernel, const TopoDS_Face &image, const TopoDS_Edge &result,
                   const occ::handle<Geom_Surface> &surface, const TopLoc_Location &location) {
    if (GeomAdaptor_Surface(surface).GetType() == GeomAbs_Plane) {
      return;
    }
    double from = 0.0, to = 0.0, first = 0.0, last = 0.0;
    BRep_Tool::Range(result, first, last);
    const occ::handle<Geom_Curve> curve = curve_of(kernel, from, to);
    occ::handle<Geom2d_Curve> flat = BRep_Tool::CurveOnSurface(kernel, image, from, to);
    if (flat.IsNull()) {
      refuse("an edge has no curve on its face");
    }
    double tolerance = BRep_Tool::Tolerance(kernel);
    const auto fits = [&] {
      double gap = 0.0;
      constexpr int SAMPLES = 16;
      for (int i = 0; i <= SAMPLES; ++i) {
        const double at = first + (last - first) * i / SAMPLES;
        const gp_Pnt2d uv = flat->Value(at);
        const gp_Pnt on = surface->Value(uv.X(), uv.Y()).Transformed(location.Transformation());
        gap = std::max(gap, on.Distance(curve->Value(at)));
      }
      if (gap > std::max(ON, tolerance)) {
        return false;
      }
      tolerance = std::max(tolerance, gap * 1.01);
      return true;
    };
    if (BRep_Tool::IsClosed(kernel, image)) {
      if (!fits()) {
        refuse("a new seam does not lie on its face");
      }
      const auto other = BRep_Tool::CurveOnSurface(TopoDS::Edge(kernel.Reversed()), image, from, to);
      builder.UpdateEdge(result, flat, other, surface, location, tolerance);
      builder.Continuity(result, surface, surface, location, location, GeomAbs_CN);
    } else {
      if (!fits()) {
        // The kernel extends a spline face, which can shift where its points lie on it.
        const auto world = occ::down_cast<Geom_Surface>(surface->Transformed(location.Transformation()));
        flat = GeomProjLib::Curve2d(curve, first, last, world);
        if (flat.IsNull() || !fits()) {
          refuse("a new edge does not lie on its face");
        }
      }
      builder.UpdateEdge(result, flat, surface, location, tolerance);
    }
    builder.Range(result, first, last);
  }

  TopoDS_Shape rebuilt(const TopoDS_Shape &shape) {
    if (const TopoDS_Shape *known = made.Seek(shape)) {
      return known->Oriented(TopAbs::Compose(known->Orientation(), shape.Orientation()));
    }
    bool same = true;
    std::vector<TopoDS_Shape> parts;
    for (TopoDS_Iterator it(shape.Oriented(TopAbs_FORWARD)); it.More(); it.Next()) {
      parts.push_back(rebuilt(it.Value()));
      same &= parts.back().IsSame(it.Value());
    }
    TopoDS_Shape result = shape.Oriented(TopAbs_FORWARD);
    if (!same) {
      result = shape.EmptyCopied().Oriented(TopAbs_FORWARD);
      result.Location(TopLoc_Location());
      for (const TopoDS_Shape &part : parts) {
        builder.Add(result, part);
      }
      result.Closed(shape.Closed());
    }
    made.Bind(shape, result);
    return result.Oriented(shape.Orientation());
  }

  TopoDS_Shape solid;
  double distance;
  // The picked faces and their corners.
  ShapeSet moved, corners;
  // What each part of the solid became, oriented as it lies in the forward part, and the kernel's own edge for each new one.
  NCollection_DataMap<TopoDS_Shape, TopoDS_Shape, TopTools_ShapeMapHasher> made, kernel_edges;
  // The corners of the moved faces with the ends their edges have now.
  std::vector<std::pair<TopoDS_Shape, TopoDS_Shape>> ends_now;
  NCollection_List<TopoDS_Shape> images;
  BRep_Builder builder;
};
} // namespace

ShapeOperation ShapeOperation::offset_patch(const Shape &solid, const ShapeList &faces, double distance) {
  ShapeOperation op;
  op.maker = std::make_unique<PatchOffset>(solid.shape, faces, distance);
  op.maker->Build();
  return op;
}

} // namespace occara::shape
