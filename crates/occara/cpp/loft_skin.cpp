#include "loft_skin.hpp"
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepGProp.hxx>
#include <BRepLib.hxx>
#include <BRep_Builder.hxx>
#include <GProp_GProps.hxx>
#include <Geom2d_Line.hxx>
#include <Precision.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Shell.hxx>
#include <TopoDS_Vertex.hxx>
#include <TopoDS_Wire.hxx>
#include <algorithm>

namespace occara::shape {

namespace {

// How far two neighbors may lie apart along the edge they share.
constexpr double APART = 1e-6;

struct Place {
  double v;
  gp_Pnt at;
  gp_Vec around;
  gp_Vec along;
  gp_Vec normal;
};

Place place(const SideSurface &side, double u, double v) {
  gp_Pnt at;
  gp_Vec around;
  gp_Vec along;
  side->D1(u, v, at, around, along);
  return {v, at, around, along, around.Crossed(along)};
}

// Whether the side turns over between `a` and `b` at one place instead of round a bend.
bool turns_over(const SideSurface &side, double u, Place a, Place b) {
  // A bend tighter than this has walls of a few micrometers beside it.
  constexpr double TIGHTEST = 1e-6;
  for (int halving = 0; halving < 60; ++halving) {
    const Place middle = place(side, u, (a.v + b.v) / 2.0);
    if (a.at.Distance(middle.at) + middle.at.Distance(b.at) < TIGHTEST) {
      break;
    }
    if (a.normal.Dot(middle.normal) < 0.0) {
      b = middle;
    } else if (middle.normal.Dot(b.normal) < 0.0) {
      a = middle;
    } else {
      return false;
    }
  }
  return true;
}

TopoDS_Vertex vertex_at(const gp_Pnt &point) {
  TopoDS_Vertex vertex;
  BRep_Builder().MakeVertex(vertex, point, APART);
  return vertex;
}

// An edge along `curve`, or one without a length at a point, where `curve` is null.
TopoDS_Edge edge_along(const occ::handle<Geom_Curve> &curve, const TopoDS_Vertex &from, const TopoDS_Vertex &to,
                       double end) {
  const BRep_Builder builder;
  TopoDS_Edge edge;
  if (curve.IsNull()) {
    builder.MakeEdge(edge);
    builder.Degenerated(edge, true);
  } else {
    builder.MakeEdge(edge, curve, Precision::Confusion());
  }
  builder.Add(edge, from.Oriented(TopAbs_FORWARD));
  builder.Add(edge, to.Oriented(TopAbs_REVERSED));
  builder.Range(edge, 0.0, end);
  return edge;
}

occ::handle<Geom2d_Curve> line_on(double u, double v, const gp_Dir2d &way) {
  return new Geom2d_Line(gp_Pnt2d(u, v), way);
}

// The flat face inside `edges`, which its sides hold as `held` does.
TopoDS_Face cap_of(const std::vector<TopoDS_Edge> &edges, TopAbs_Orientation held) {
  const BRep_Builder builder;
  TopoDS_Wire wire;
  builder.MakeWire(wire);
  for (const TopoDS_Edge &edge : edges) {
    builder.Add(wire, edge);
  }
  wire.Closed(true);
  BRepBuilderAPI_MakeFace made(wire, true);
  if (!made.IsDone()) {
    throw StdFail_NotDone("BRepBuilderAPI_MakeFace built no end of the loft");
  }
  TopoDS_Face cap = made.Face();
  for (TopExp_Explorer edge(cap, TopAbs_EDGE); edge.More(); edge.Next()) {
    if (edge.Current().IsSame(edges.front()) && edge.Current().Orientation() == held) {
      cap.Reverse();
      break;
    }
  }
  return cap;
}

} // namespace

bool folds(const SideSurface &side) {
  constexpr int ACROSS = 9;
  constexpr int ALONG = 96;
  constexpr double NOTHING = 1e-7;
  double first = 0.0;
  double last = 0.0;
  double from = 0.0;
  double to = 0.0;
  side->Bounds(first, last, from, to);
  for (int i = 0; i < ACROSS; ++i) {
    const double u = first + (last - first) * (i + 0.5) / ACROSS;
    std::vector<Place> places{place(side, u, from)};
    for (int span = side->FirstVKnotIndex(); span < side->LastVKnotIndex(); ++span) {
      const double start = side->VKnot(span);
      const double length = side->VKnot(span + 1) - start;
      for (int k = 1; k <= ALONG; ++k) {
        places.push_back(place(side, u, start + length * k / ALONG));
      }
    }
    double widest = 0.0;
    double fastest = 0.0;
    for (const Place &place : places) {
      widest = std::max(widest, place.around.Magnitude());
      fastest = std::max(fastest, place.along.Magnitude());
    }
    const Place *before = nullptr;
    for (const Place &next : places) {
      const double width = next.around.Magnitude();
      if (width < NOTHING * widest) {
        // The point a side runs into.
        continue;
      }
      // Where a side stands still it is about to fold, and has no normal the kernel could go by.
      if (next.normal.Magnitude() < NOTHING * width * fastest ||
          (before != nullptr && before->normal.Dot(next.normal) < 0.0 && turns_over(side, u, *before, next))) {
        return true;
      }
      before = &next;
    }
  }
  return false;
}

LoftSkin LoftSkin::of(const std::vector<SideSurface> &surfaces, const std::array<bool, 2> &points) {
  const BRep_Builder builder;
  const size_t count = surfaces.size();
  const double end = surfaces.front()->VKnot(surfaces.front()->LastVKnotIndex());
  const std::array<double, 2> levels{0.0, end};
  std::array<std::vector<TopoDS_Vertex>, 2> corners;
  std::array<std::vector<TopoDS_Edge>, 2> rims;
  std::vector<TopoDS_Edge> seams;
  for (size_t level = 0; level < 2; ++level) {
    for (size_t i = 0; i < count; ++i) {
      corners[level].push_back(points[level] && i > 0 ? corners[level][0]
                                                      : vertex_at(surfaces[i]->Value(0.0, levels[level])));
    }
  }
  for (size_t i = 0; i < count; ++i) {
    const SideSurface &before = surfaces[(i + count - 1) % count];
    for (int k = 0; k <= 16; ++k) {
      const double v = end * k / 16;
      if (before->Value(1.0, v).Distance(surfaces[i]->Value(0.0, v)) > APART) {
        throw StdFail_NotDone("the sides of the loft don't close");
      }
    }
    seams.push_back(edge_along(surfaces[i]->UIso(0.0), corners[0][i], corners[1][i], end));
    for (size_t level = 0; level < 2; ++level) {
      const occ::handle<Geom_Curve> rim = points[level] ? nullptr : surfaces[i]->VIso(levels[level]);
      rims[level].push_back(edge_along(rim, corners[level][i], corners[level][(i + 1) % count], 1.0));
    }
  }

  LoftSkin skin;
  for (size_t i = 0; i < count; ++i) {
    TopoDS_Face face;
    builder.MakeFace(face, surfaces[i], Precision::Confusion());
    const TopoDS_Edge &left = seams[i];
    const TopoDS_Edge &right = seams[(i + 1) % count];
    const occ::handle<Geom2d_Curve> at_left = line_on(0.0, 0.0, gp::DY2d());
    const occ::handle<Geom2d_Curve> at_right = line_on(1.0, 0.0, gp::DY2d());
    for (size_t level = 0; level < 2; ++level) {
      builder.UpdateEdge(rims[level][i], line_on(0.0, levels[level], gp::DX2d()), face, Precision::Confusion());
      builder.Range(rims[level][i], face, 0.0, 1.0);
    }
    if (count == 1) {
      builder.UpdateEdge(left, at_right, at_left, face, APART);
      builder.Continuity(left, face, face, GeomAbs_C0);
    } else {
      builder.UpdateEdge(left, at_left, face, APART);
      builder.UpdateEdge(right, at_right, face, APART);
    }
    TopoDS_Wire wire;
    builder.MakeWire(wire);
    builder.Add(wire, rims[0][i].Oriented(TopAbs_FORWARD));
    builder.Add(wire, right.Oriented(TopAbs_FORWARD));
    builder.Add(wire, rims[1][i].Oriented(TopAbs_REVERSED));
    builder.Add(wire, left.Oriented(TopAbs_REVERSED));
    wire.Closed(true);
    builder.Add(face, wire);
    skin.sides.push_back(face);
  }
  for (size_t level = 0; level < 2; ++level) {
    if (!points[level]) {
      skin.caps[level] = cap_of(rims[level], level == 0 ? TopAbs_FORWARD : TopAbs_REVERSED);
    }
  }

  const auto enclose = [&] {
    TopoDS_Shell shell;
    builder.MakeShell(shell);
    for (const TopoDS_Face &side : skin.sides) {
      builder.Add(shell, side);
    }
    for (const TopoDS_Face &cap : skin.caps) {
      if (!cap.IsNull()) {
        builder.Add(shell, cap);
      }
    }
    shell.Closed(true);
    builder.MakeSolid(skin.solid);
    builder.Add(skin.solid, shell);
  };
  enclose();
  GProp_GProps props;
  BRepGProp::VolumeProperties(skin.solid, props);
  if (props.Mass() < 0.0) {
    // The kernel's fillets come out broken on a shell that is reversed as a whole.
    for (TopoDS_Face &side : skin.sides) {
      side.Reverse();
    }
    for (TopoDS_Face &cap : skin.caps) {
      if (!cap.IsNull()) {
        cap.Reverse();
      }
    }
    enclose();
  }
  BRepLib::EncodeRegularity(skin.solid);
  return skin;
}

} // namespace occara::shape
