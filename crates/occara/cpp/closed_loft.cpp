#include "closed_loft.hpp"
#include "section_match.hpp"
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_Sewing.hxx>
#include <BRepLib.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <BSplCLib.hxx>
#include <GeomConvert.hxx>
#include <GeomConvert_ApproxCurve.hxx>
#include <GeomFill_Profiler.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <Geom_Conic.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <NCollection_Array1.hxx>
#include <NCollection_Array2.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Solid.hxx>
#include <math_Matrix.hxx>

namespace occara::shape {

namespace {

// The curve of `edge` over 0 to 1 in wire direction, without weights as `BRepOffsetAPI_ThruSections` makes it.
occ::handle<Geom_BSplineCurve> section_curve(const TopoDS_Edge &edge) {
  double from = 0.0;
  double to = 0.0;
  const occ::handle<Geom_Curve> basis = BRep_Tool::Curve(edge, from, to);
  if (basis.IsNull()) {
    throw StdFail_NotDone("a section of the closed loft has an edge without a curve");
  }
  const occ::handle<Geom_Curve> trimmed = new Geom_TrimmedCurve(basis, from, to);
  occ::handle<Geom_BSplineCurve> curve = GeomConvert::CurveToBSplineCurve(trimmed);
  if (curve->IsRational()) {
    GeomConvert_ApproxCurve plain(trimmed, Precision::Confusion(), GeomAbs_C1, 16, 14);
    if (!plain.HasResult()) {
      throw StdFail_NotDone("GeomConvert_ApproxCurve could not follow a section of the closed loft");
    }
    curve = plain.Curve();
  }
  NCollection_Array1<double> knots(curve->Knots());
  BSplCLib::Reparametrize(0.0, 1.0, knots);
  curve->SetKnots(knots);
  if (edge.Orientation() == TopAbs_REVERSED) {
    curve->Reverse();
  }
  return curve;
}

// Poles of the curves that run through the same edge of every section, one row per section.
struct Strip {
  std::vector<NCollection_Array1<gp_Pnt>> rows;
  NCollection_Array1<double> knots;
  NCollection_Array1<int> multiplicities;
  int degree;
};

Strip strip(const std::vector<occ::handle<Geom_BSplineCurve>> &curves) {
  GeomFill_Profiler profiler;
  for (const occ::handle<Geom_BSplineCurve> &curve : curves) {
    profiler.AddCurve(curve);
  }
  profiler.Perform(Precision::PConfusion());
  Strip strip{{},
              NCollection_Array1<double>(1, profiler.NbKnots()),
              NCollection_Array1<int>(1, profiler.NbKnots()),
              profiler.Degree()};
  profiler.KnotsAndMults(strip.knots, strip.multiplicities);
  for (size_t i = 0; i < curves.size(); ++i) {
    NCollection_Array1<gp_Pnt> row(1, profiler.NbPoles());
    profiler.Poles(static_cast<int>(i) + 1, row);
    strip.rows.push_back(row);
  }
  return strip;
}

// How far each section lies from the next on average.
std::vector<double> gaps(const std::vector<Strip> &strips) {
  const size_t count = strips.front().rows.size();
  std::vector<double> gaps(count, 0.0);
  int poles = 0;
  for (const Strip &strip : strips) {
    poles += strip.rows.front().Length();
    for (size_t i = 0; i < count; ++i) {
      for (int u = 1; u <= strip.rows[i].Length(); ++u) {
        gaps[i] += strip.rows[i](u).Distance(strip.rows[(i + 1) % count](u));
      }
    }
  }
  for (double &gap : gaps) {
    gap /= poles;
    if (gap <= Precision::Confusion()) {
      throw StdFail_NotDone("two sections of the closed loft lie in the same place");
    }
  }
  return gaps;
}

// The slope at section `i` of the closed cubic spline through points `gaps` apart is the sum of
// `slopes(i, j)` times point `j`.
math_Matrix slope_shares(const std::vector<double> &gaps) {
  const int count = static_cast<int>(gaps.size());
  math_Matrix bend(1, count, 1, count, 0.0);
  math_Matrix pull(1, count, 1, count, 0.0);
  for (int i = 1; i <= count; ++i) {
    const int before = i == 1 ? count : i - 1;
    const int after = i == count ? 1 : i + 1;
    const double back = 1.0 / gaps[before - 1];
    const double on = 1.0 / gaps[i - 1];
    bend(i, before) += back;
    bend(i, i) += 2.0 * (back + on);
    bend(i, after) += on;
    pull(i, before) -= 3.0 * back * back;
    pull(i, i) += 3.0 * (back * back - on * on);
    pull(i, after) += 3.0 * on * on;
  }
  bend.Invert();
  return bend * pull;
}

occ::handle<Geom_BSplineSurface> ring_surface(const Strip &strip, const std::vector<double> &gaps,
                                              const math_Matrix &slopes) {
  const int count = static_cast<int>(gaps.size());
  const int across = strip.rows.front().Length();
  NCollection_Array2<gp_Pnt> poles(1, across, 1, 2 * count + 2);
  for (int u = 1; u <= across; ++u) {
    for (int i = 0; i <= count; ++i) {
      const int section = i % count;
      const gp_XYZ at = strip.rows[section](u).XYZ();
      gp_XYZ slope(0.0, 0.0, 0.0);
      for (int j = 0; j < count; ++j) {
        slope += strip.rows[j](u).XYZ() * slopes(section + 1, j + 1);
      }
      const double before = gaps[(section + count - 1) % count] / 3.0;
      const double after = gaps[section] / 3.0;
      poles(u, 2 * i + 1) = i == 0 ? gp_Pnt(at) : gp_Pnt(at - slope * before);
      poles(u, 2 * i + 2) = i == count ? gp_Pnt(at) : gp_Pnt(at + slope * after);
    }
  }
  NCollection_Array1<double> knots(1, count + 1);
  NCollection_Array1<int> multiplicities(1, count + 1);
  double along = 0.0;
  for (int i = 0; i <= count; ++i) {
    knots(i + 1) = along;
    multiplicities(i + 1) = i == 0 || i == count ? 4 : 2;
    along += i < count ? gaps[i] : 0.0;
  }
  return new Geom_BSplineSurface(poles, strip.knots, knots, strip.multiplicities, multiplicities,
                                 strip.degree, 3);
}

// A solid of one forward shell with the faces of `shape` as they are turned in it.
TopoDS_Solid solid_of(const TopoDS_Shape &shape) {
  BRep_Builder builder;
  TopoDS_Shell shell;
  builder.MakeShell(shell);
  for (TopExp_Explorer face(shape, TopAbs_FACE); face.More(); face.Next()) {
    builder.Add(shell, face.Current());
  }
  shell.Closed(true);
  TopoDS_Solid solid;
  builder.MakeSolid(solid);
  builder.Add(solid, shell);
  return solid;
}

} // namespace

ClosedLoft ClosedLoft::through(const ShapeList &sections) {
  std::vector<TopoDS_Wire> wires;
  for (const Shape &section : sections.shapes) {
    wires.push_back(TopoDS::Wire(section.shape));
  }
  if (wires.size() < 3) {
    throw StdFail_NotDone("a closed loft needs at least three sections");
  }
  const SectionMatch match = SectionMatch::along_the_turn(wires, true);

  std::vector<Strip> strips;
  for (size_t side = 0; side < match.edges[0].size(); ++side) {
    std::vector<occ::handle<Geom_BSplineCurve>> curves;
    for (const std::vector<TopoDS_Edge> &edges : match.edges) {
      curves.push_back(section_curve(edges[side]));
    }
    strips.push_back(strip(curves));
  }
  const std::vector<double> apart = gaps(strips);
  const math_Matrix slopes = slope_shares(apart);

  BRepBuilderAPI_Sewing sewing(1e-6);
  std::vector<TopoDS_Shape> sides;
  for (const Strip &strip : strips) {
    BRepBuilderAPI_MakeFace face(ring_surface(strip, apart, slopes), Precision::Confusion());
    if (!face.IsDone()) {
      throw StdFail_NotDone("BRepBuilderAPI_MakeFace built no side of the closed loft");
    }
    sides.push_back(face.Shape());
    sewing.Add(face.Shape());
  }
  sewing.Perform();
  if (sewing.NbFreeEdges() > 0 || sewing.NbMultipleEdges() > 0) {
    throw StdFail_NotDone("the sides of the closed loft don't close");
  }
  TopoDS_Solid solid = solid_of(sewing.SewedShape());
  if (!BRepLib::OrientClosedSolid(solid)) {
    throw StdFail_NotDone("the closed loft has no inside");
  }
  // An inside out ring gets its shell reversed, on which the kernel's fillets come out broken.
  solid = solid_of(solid);
  BRepLib::EncodeRegularity(solid);

  ClosedLoft loft{solid};
  for (size_t i = 0; i < wires.size(); ++i) {
    for (TopExp_Explorer edge(wires[i], TopAbs_EDGE); edge.More(); edge.Next()) {
      NCollection_List<TopoDS_Shape> through;
      for (const TopoDS_Shape &part : match.pieces.Find(edge.Current())) {
        for (size_t side = 0; side < sides.size(); ++side) {
          if (match.edges[i][side].IsSame(part)) {
            through.Append(sewing.ModifiedSubShape(sides[side]));
          }
        }
      }
      loft.faces.Bind(edge.Current(), through);
    }
  }
  return loft;
}

Shape ClosedLoft::shape() const { return Shape{result}; }

ShapeList ClosedLoft::generated(const Shape &section_sub) const {
  ShapeList list;
  if (const NCollection_List<TopoDS_Shape> *found = faces.Seek(section_sub.shape)) {
    for (const TopoDS_Shape &face : *found) {
      list.shapes.push_back(Shape{face});
    }
  }
  return list;
}

} // namespace occara::shape
