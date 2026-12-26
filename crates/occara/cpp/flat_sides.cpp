#include "flat_sides.hpp"
#include <BRepAdaptor_Surface.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <Geom_Line.hxx>
#include <Geom_Plane.hxx>
#include <NCollection_Array2.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <NCollection_List.hxx>
#include <Precision.hxx>
#include <ShapeAnalysis_FreeBounds.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Iterator.hxx>
#include <TopoDS_Vertex.hxx>
#include <TopoDS_Wire.hxx>

namespace occara::shape {

namespace {

// How far a face or an edge may lie from the plane or the line that replaces it.
constexpr double OFF = Precision::Confusion();

// The plane `face` lies in with its normal, null when it is not flat, folds back over itself or is on a
// plane already.
occ::handle<Geom_Plane> plane_under(const TopoDS_Face &face) {
  const occ::handle<Geom_BSplineSurface> surface = occ::down_cast<Geom_BSplineSurface>(BRep_Tool::Surface(face));
  if (surface.IsNull()) {
    return {};
  }
  // The surface lies within its poles, so it is as flat as they are. `GeomLib_IsPlanarSurface` puts its plane up to
  // 1e-7 beside exact ones, so this one goes through the poles furthest apart.
  const NCollection_Array2<gp_Pnt> &poles = surface->Poles();
  const gp_Pnt corner = poles.Value(1, 1);
  const auto furthest = [&](const auto &reach) {
    gp_Pnt best = corner;
    for (const gp_Pnt &pole : poles) {
      best = reach(pole) > reach(best) ? pole : best;
    }
    return best;
  };
  const gp_Vec along(corner, furthest([&](const gp_Pnt &pole) { return corner.SquareDistance(pole); }));
  const gp_Vec across(
      corner, furthest([&](const gp_Pnt &pole) { return along.CrossSquareMagnitude(gp_Vec(corner, pole)); }));
  const gp_Vec upright = along.Crossed(across);
  if (upright.Magnitude() <= OFF * along.Magnitude()) {
    return {};
  }
  const gp_Pln plane(corner, gp_Dir(upright));
  for (const gp_Pnt &pole : poles) {
    if (plane.Distance(pole) > OFF) {
      return {};
    }
  }
  // Which way each cell between four poles faces. A side through sections that go back over themselves has cells of
  // both kinds, and its outline runs back on itself, which no face on a plane may have.
  bool along_upright = false;
  bool against_upright = false;
  const gp_Vec normal = upright.Normalized();
  for (int u = 1; u < surface->NbUPoles(); ++u) {
    for (int v = 1; v < surface->NbVPoles(); ++v) {
      const gp_Vec rising(poles.Value(u, v), poles.Value(u + 1, v + 1));
      const gp_Vec falling(poles.Value(u + 1, v), poles.Value(u, v + 1));
      const double turned = rising.Crossed(falling).Dot(normal);
      const double least = OFF * (rising.Magnitude() + falling.Magnitude());
      along_upright = along_upright || turned > least;
      against_upright = against_upright || turned < -least;
    }
  }
  if (along_upright == against_upright) {
    return {};
  }
  return new Geom_Plane(corner, gp_Dir(along_upright ? normal : normal.Reversed()));
}

// `edge` on a line between the same corners, null when it bends or is on a line already.
TopoDS_Edge line_under(const TopoDS_Edge &edge) {
  double from = 0.0;
  double to = 0.0;
  const occ::handle<Geom_BSplineCurve> curve = occ::down_cast<Geom_BSplineCurve>(BRep_Tool::Curve(edge, from, to));
  if (curve.IsNull()) {
    return {};
  }
  const gp_Pnt start = curve->Value(from);
  const gp_Pnt end = curve->Value(to);
  if (start.Distance(end) <= OFF) {
    return {};
  }
  const gp_Lin line(start, gp_Dir(gp_Vec(start, end)));
  double along = 0.0;
  for (int i = 1; i <= curve->NbPoles(); ++i) {
    // A curve whose poles run back could be longer than the line.
    const double next = gp_Vec(start, curve->Pole(i)).Dot(gp_Vec(line.Direction()));
    if (line.Distance(curve->Pole(i)) > OFF || next < along - OFF) {
      return {};
    }
    along = next;
  }
  const BRep_Builder builder;
  TopoDS_Vertex first;
  TopoDS_Vertex last;
  TopExp::Vertices(edge, first, last);
  TopoDS_Edge straight;
  builder.MakeEdge(straight, new Geom_Line(line), BRep_Tool::Tolerance(edge));
  builder.Add(straight, first.Oriented(TopAbs_FORWARD));
  builder.Add(straight, last.Oriented(TopAbs_REVERSED));
  builder.Range(straight, 0.0, start.Distance(end));
  return straight;
}

// `sub` as `swaps` has it, turned as it is.
TopoDS_Shape swapped(const FlatSides::Swaps &swaps, const TopoDS_Shape &sub) {
  const TopoDS_Shape *other = swaps.Seek(sub);
  return other == nullptr || other->IsNull() ? sub : other->Oriented(sub.Orientation());
}

} // namespace

FlatSides FlatSides::of(const Shape &solid) {
  FlatSides sides;
  sides.result = solid.shape;
  NCollection_DataMap<TopoDS_Shape, occ::handle<Geom_Plane>, TopTools_ShapeMapHasher> planes;
  for (TopExp_Explorer face(solid.shape, TopAbs_FACE); face.More(); face.Next()) {
    const occ::handle<Geom_Plane> plane = plane_under(TopoDS::Face(face.Current()));
    if (!plane.IsNull()) {
      planes.Bind(face.Current(), plane);
    }
  }
  if (planes.IsEmpty()) {
    return sides;
  }

  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> beside;
  TopExp::MapShapesAndAncestors(solid.shape, TopAbs_EDGE, TopAbs_FACE, beside);
  for (int i = 1; i <= beside.Extent(); ++i) {
    const TopoDS_Edge &edge = TopoDS::Edge(beside.FindKey(i));
    bool flat = true;
    bool seam = false;
    for (const TopoDS_Shape &face : beside(i)) {
      const bool swaps = planes.IsBound(face);
      flat = flat && (swaps || BRepAdaptor_Surface(TopoDS::Face(face)).GetType() == GeomAbs_Plane);
      seam = seam || (swaps && BRep_Tool::IsClosed(edge, TopoDS::Face(face)));
    }
    if (flat && (seam || BRep_Tool::Degenerated(edge))) {
      // A plane needs neither a seam nor an edge without a length.
      sides.swaps.Bind(edge, TopoDS_Shape());
    } else if (flat) {
      const TopoDS_Edge line = line_under(edge);
      if (!line.IsNull()) {
        sides.swaps.Bind(edge, line);
      }
    }
  }

  const BRep_Builder builder;
  for (TopExp_Explorer faces(solid.shape, TopAbs_FACE); faces.More(); faces.Next()) {
    const TopoDS_Face face = TopoDS::Face(faces.Current().Oriented(TopAbs_FORWARD));
    const occ::handle<Geom_Plane> *plane = planes.Seek(face);
    bool touched = plane != nullptr;
    for (TopExp_Explorer edge(face, TopAbs_EDGE); edge.More() && !touched; edge.Next()) {
      touched = sides.swaps.IsBound(edge.Current());
    }
    if (!touched) {
      continue;
    }
    TopoDS_Face made;
    if (plane != nullptr) {
      builder.MakeFace(made, *plane, BRep_Tool::Tolerance(face));
    } else {
      made = TopoDS::Face(face.EmptyCopied());
    }
    for (TopoDS_Iterator wires(face); wires.More(); wires.Next()) {
      auto edges = occ::handle<NCollection_HSequence<TopoDS_Shape>>(new NCollection_HSequence<TopoDS_Shape>);
      bool opened = false;
      // As the wire holds them, which can itself be reversed.
      for (TopoDS_Iterator edge(wires.Value(), false); edge.More(); edge.Next()) {
        const TopoDS_Shape *swap = sides.swaps.Seek(edge.Value());
        if (swap != nullptr && swap->IsNull()) {
          opened = opened || !BRep_Tool::Degenerated(TopoDS::Edge(edge.Value()));
        } else {
          edges->Append(swapped(sides.swaps, edge.Value()));
        }
      }
      if (opened) {
        // Without its seam the outline of a ring falls into the inner and the outer one.
        const occ::handle<NCollection_HSequence<TopoDS_Shape>> loops =
            ShapeAnalysis_FreeBounds::ConnectEdgesToWires(edges, OFF, true);
        for (const TopoDS_Shape &loop : *loops) {
          builder.Add(made, loop.Oriented(TopAbs::Compose(loop.Orientation(), wires.Value().Orientation())));
        }
        continue;
      }
      TopoDS_Wire wire;
      builder.MakeWire(wire);
      for (const TopoDS_Shape &edge : *edges) {
        builder.Add(wire, edge);
      }
      wire.Closed(true);
      builder.Add(made, wire.Oriented(wires.Value().Orientation()));
    }
    sides.swaps.Bind(face, made);
  }

  TopoDS_Shape whole = solid.shape.EmptyCopied();
  whole.Orientation(TopAbs_FORWARD);
  for (TopoDS_Iterator shells(solid.shape, false); shells.More(); shells.Next()) {
    TopoDS_Shape shell = shells.Value().EmptyCopied();
    const TopAbs_Orientation turned = shell.Orientation();
    shell.Orientation(TopAbs_FORWARD);
    for (TopoDS_Iterator face(shells.Value(), false); face.More(); face.Next()) {
      builder.Add(shell, swapped(sides.swaps, face.Value()));
    }
    shell.Closed(true);
    builder.Add(whole, shell.Oriented(turned));
  }
  sides.result = whole.Oriented(solid.shape.Orientation());
  return sides;
}

Shape FlatSides::shape() const { return Shape{result}; }

ShapeList FlatSides::modified(const Shape &sub) const {
  ShapeList list;
  const TopoDS_Shape *swap = swaps.Seek(sub.shape);
  if (swap != nullptr && !swap->IsNull()) {
    list.shapes.push_back(Shape{swapped(swaps, sub.shape)});
  }
  return list;
}

bool FlatSides::is_deleted(const Shape &sub) const {
  const TopoDS_Shape *swap = swaps.Seek(sub.shape);
  return swap != nullptr && swap->IsNull();
}

} // namespace occara::shape
