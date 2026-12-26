#include "loft_sides.hpp"
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <BSplCLib.hxx>
#include <GeomConvert.hxx>
#include <GeomConvert_ApproxCurve.hxx>
#include <GeomFill_Profiler.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS_Shell.hxx>

namespace occara::shape {

occ::handle<Geom_BSplineCurve> section_curve(const TopoDS_Edge &edge) {
  double from = 0.0;
  double to = 0.0;
  const occ::handle<Geom_Curve> basis = BRep_Tool::Curve(edge, from, to);
  if (basis.IsNull()) {
    throw StdFail_NotDone("a section of the loft has an edge without a curve");
  }
  const occ::handle<Geom_Curve> trimmed = new Geom_TrimmedCurve(basis, from, to);
  occ::handle<Geom_BSplineCurve> curve = GeomConvert::CurveToBSplineCurve(trimmed);
  if (curve->IsRational()) {
    GeomConvert_ApproxCurve plain(trimmed, Precision::Confusion(), GeomAbs_C1, 16, 14);
    if (!plain.HasResult()) {
      throw StdFail_NotDone("GeomConvert_ApproxCurve could not follow a section of the loft");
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

Strip Strip::of(const std::vector<occ::handle<Geom_BSplineCurve>> &curves) {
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

} // namespace occara::shape
