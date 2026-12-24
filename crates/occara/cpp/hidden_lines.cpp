#include "hidden_lines.hpp"
#include <BRepAdaptor_Curve.hxx>
#include <BRepLib.hxx>
#include <GCPnts_QuasiUniformDeflection.hxx>
#include <HLRAlgo_Projector.hxx>
#include <HLRBRep_Algo.hxx>
#include <HLRBRep_HLRToShape.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <gp_Ax2.hxx>

namespace occara::shape {

namespace {

void append(HiddenLines &out, const TopoDS_Shape &compound, std::uint8_t kind, bool hidden, double deflection) {
  if (compound.IsNull()) {
    return;
  }
  BRepLib::BuildCurves3d(compound);
  for (TopExp_Explorer it(compound, TopAbs_EDGE); it.More(); it.Next()) {
    const BRepAdaptor_Curve curve(TopoDS::Edge(it.Current()));
    const std::size_t start = out.points.size() / 2;
    const GCPnts_QuasiUniformDeflection sampled(curve, deflection);
    if (!sampled.IsDone()) {
      continue;
    }
    for (int i = 1; i <= sampled.NbPoints(); ++i) {
      const gp_Pnt point = sampled.Value(i);
      out.points.push_back(point.X());
      out.points.push_back(point.Y());
    }
    out.starts.push_back(start);
    out.counts.push_back(out.points.size() / 2 - start);
    out.kinds.push_back(kind);
    out.hidden.push_back(hidden ? 1 : 0);
  }
}

void collect(HiddenLines &out, HLRBRep_HLRToShape &shapes, double deflection) {
  append(out, shapes.VCompound(), 0, false, deflection);
  append(out, shapes.Rg1LineVCompound(), 1, false, deflection);
  append(out, shapes.RgNLineVCompound(), 2, false, deflection);
  append(out, shapes.OutLineVCompound(), 3, false, deflection);
  append(out, shapes.HCompound(), 0, true, deflection);
  append(out, shapes.Rg1LineHCompound(), 1, true, deflection);
  append(out, shapes.RgNLineHCompound(), 2, true, deflection);
  append(out, shapes.OutLineHCompound(), 3, true, deflection);
}

} // namespace

HiddenLines HiddenLines::of(const Shape &shape, const double *right, const double *up, double deflection) {
  const gp_Dir x(right[0], right[1], right[2]);
  const gp_Dir y(up[0], up[1], up[2]);
  const Handle(HLRBRep_Algo) algo = new HLRBRep_Algo();
  algo->Add(shape.shape);
  algo->Projector(HLRAlgo_Projector(gp_Ax2(gp_Pnt(0, 0, 0), x.Crossed(y), x)));
  algo->Update();
  algo->Hide();
  HLRBRep_HLRToShape shapes(algo);
  HiddenLines out;
  collect(out, shapes, deflection);
  return out;
}

} // namespace occara::shape
