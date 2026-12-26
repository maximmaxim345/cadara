#pragma once
#include "Geom_BSplineCurve.hxx"
#include "NCollection_Array1.hxx"
#include "TopoDS_Edge.hxx"
#include "TopoDS_Solid.hxx"
#include "gp_Pnt.hxx"
#include <vector>

namespace occara::shape {

// The curve of `edge` over 0 to 1 in wire direction, without weights as `BRepOffsetAPI_ThruSections` makes it.
occ::handle<Geom_BSplineCurve> section_curve(const TopoDS_Edge &edge);

// Poles of the curves that run through the same edge of every section, one row per curve.
struct Strip {
  std::vector<NCollection_Array1<gp_Pnt>> rows;
  NCollection_Array1<double> knots;
  NCollection_Array1<int> multiplicities;
  int degree;

  static Strip of(const std::vector<occ::handle<Geom_BSplineCurve>> &curves);
};

// A solid of one forward shell with the faces of `shape` as they are turned in it.
TopoDS_Solid solid_of(const TopoDS_Shape &shape);

} // namespace occara::shape
