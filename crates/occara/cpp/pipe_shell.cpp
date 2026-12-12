#include "pipe_shell.hpp"
#include <BRepAdaptor_CompCurve.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepLib.hxx>
#include <BRep_Builder.hxx>
#include <Geom2d_Line.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <TColStd_Array1OfInteger.hxx>
#include <TColStd_HArray1OfReal.hxx>
#include <TColgp_Array2OfPnt.hxx>
#include <TopoDS_Compound.hxx>
#include <BRepAdaptor_Curve.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepLProp_CLProps.hxx>
#include <BRepTools.hxx>
#include <BRepTools_WireExplorer.hxx>
#include <BRep_Tool.hxx>
#include <GCPnts_AbscissaPoint.hxx>
#include <GCPnts_UniformAbscissa.hxx>
#include <GeomAPI_Interpolate.hxx>
#include <Geom_Plane.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <GeomAPI_IntCS.hxx>
#include <Law_Interpol.hxx>
#include <Law_Linear.hxx>
#include <TColgp_Array1OfPnt2d.hxx>
#include <Standard_Failure.hxx>
#include <TColgp_HArray1OfPnt.hxx>
#include <TopExp.hxx>
#include <TopTools_ListOfShape.hxx>
#include <algorithm>
#include <cmath>

namespace occara::shape {

namespace {

constexpr int SAMPLES_PER_EDGE = 24;
constexpr double SAMPLES_PER_TURN = 16.0;
constexpr double MAX_TWIST = 100.0 * 2.0 * M_PI;

std::vector<TopoDS_Wire> face_wires(const TopoDS_Face &face) {
  const TopoDS_Wire outer = BRepTools::OuterWire(face);
  std::vector<TopoDS_Wire> wires{outer};
  for (TopExp_Explorer explorer(face, TopAbs_WIRE); explorer.More();
       explorer.Next()) {
    if (!explorer.Current().IsSame(outer)) {
      wires.push_back(TopoDS::Wire(explorer.Current()));
    }
  }
  return wires;
}

double distance(const TopoDS_Shape &a, const TopoDS_Shape &b) {
  BRepExtrema_DistShapeShape extrema(a, b);
  return extrema.IsDone() && extrema.NbSolution() > 0 ? extrema.Value()
                                                      : HUGE_VAL;
}

// Whether `shape` lies nearer the spine's last vertex than its first.
bool at_spine_end(const TopoDS_Shape &shape, const TopoDS_Wire &spine) {
  if (spine.Closed()) {
    return false;
  }
  TopoDS_Vertex first, last;
  TopExp::Vertices(spine, first, last);
  return distance(shape, last) < distance(shape, first) - Precision::Confusion();
}

struct SpineSample {
  gp_Pnt point;
  gp_Vec tangent;
  // Arc length from the spine's start.
  double along;
};

// Samples of each spine edge in wire order, both ends included, denser where
// `twist` radians spread along the spine turn an edge more than once.
std::vector<std::vector<SpineSample>> sample_spine(const TopoDS_Wire &spine,
                                                   double twist, double &length,
                                                   double &min_radius) {
  std::vector<std::vector<SpineSample>> edges;
  const double total = GCPnts_AbscissaPoint::Length(BRepAdaptor_CompCurve(spine));
  length = 0.0;
  min_radius = HUGE_VAL;
  for (BRepTools_WireExplorer explorer(spine); explorer.More();
       explorer.Next()) {
    const TopoDS_Edge &edge = explorer.Current();
    BRepAdaptor_Curve curve(edge);
    const double edge_length = GCPnts_AbscissaPoint::Length(curve);
    const double turns = std::abs(twist) / (2.0 * M_PI) * edge_length /
                         std::max(total, Precision::Confusion());
    GCPnts_UniformAbscissa uniform(
        curve, std::max(SAMPLES_PER_EDGE,
                        static_cast<int>(std::ceil(SAMPLES_PER_TURN * turns)) + 1));
    if (!uniform.IsDone() || edge_length <= Precision::Confusion()) {
      continue;
    }
    const bool reversed = edge.Orientation() == TopAbs_REVERSED;
    std::vector<SpineSample> samples;
    const int count = uniform.NbPoints();
    for (int i = 1; i <= count; ++i) {
      const int index = reversed ? count + 1 - i : i;
      const double parameter = uniform.Parameter(index);
      gp_Pnt point;
      gp_Vec tangent;
      curve.D1(parameter, point, tangent);
      if (tangent.Magnitude() <= gp::Resolution()) {
        continue;
      }
      tangent.Normalize();
      if (reversed) {
        tangent.Reverse();
      }
      BRepLProp_CLProps props(curve, parameter, 2, Precision::Confusion());
      if (props.IsTangentDefined() && props.Curvature() > gp::Resolution()) {
        min_radius = std::min(min_radius, 1.0 / props.Curvature());
      }
      samples.push_back(
          {point, tangent,
           length + edge_length * (i - 1) / static_cast<double>(count - 1)});
    }
    length += edge_length;
    if (samples.size() >= 2) {
      edges.push_back(std::move(samples));
    }
  }
  return edges;
}

gp_Vec reflect(const gp_Vec &v, const gp_Vec &axis, double axis_square) {
  return v - axis * (2.0 * axis.Dot(v) / axis_square);
}

// Rebuilds the spine on a ruled ribbon, one face per edge, whose normal turns `twist` radians.
bool twist_support(const TopoDS_Wire &spine, double twist, TopoDS_Wire &path,
                   TopoDS_Compound &ribbon) {
  double length = 0.0;
  double min_radius = HUGE_VAL;
  const auto edges = sample_spine(spine, twist, length, min_radius);
  if (edges.empty() || length <= Precision::Confusion()) {
    return false;
  }
  const double offset = 0.1 * std::min(length, min_radius);
  const gp_Vec start = edges.front().front().tangent;
  gp_Vec normal = start.Crossed(std::abs(start.X()) < 0.9 ? gp_Vec(1, 0, 0)
                                                           : gp_Vec(0, 1, 0));
  normal.Normalize();
  BRep_Builder builder;
  builder.MakeCompound(ribbon);
  BRepBuilderAPI_MakeWire wire;
  const SpineSample *previous = nullptr;
  TopoDS_Vertex joint;
  for (const auto &samples : edges) {
    const int count = static_cast<int>(samples.size());
    Handle(TColgp_HArray1OfPnt) along = new TColgp_HArray1OfPnt(1, count);
    Handle(TColgp_HArray1OfPnt) beside = new TColgp_HArray1OfPnt(1, count);
    Handle(TColStd_HArray1OfReal) parameters =
        new TColStd_HArray1OfReal(1, count);
    int index = 1;
    for (const SpineSample &sample : samples) {
      if (previous) {
        // Double reflection carries the normal without turning it about the spine.
        const gp_Vec step(previous->point, sample.point);
        const double step_square = step.SquareMagnitude();
        if (step_square > gp::Resolution()) {
          const gp_Vec normal_l = reflect(normal, step, step_square);
          const gp_Vec tangent_l = reflect(previous->tangent, step, step_square);
          const gp_Vec turn = sample.tangent - tangent_l;
          const double turn_square = turn.SquareMagnitude();
          normal = turn_square > gp::Resolution()
                       ? reflect(normal_l, turn, turn_square)
                       : normal_l;
        }
      }
      previous = &sample;
      const double angle = twist * sample.along / length;
      const gp_Vec binormal = sample.tangent.Crossed(normal);
      const gp_Vec out = normal * std::cos(angle) + binormal * std::sin(angle);
      const gp_Pnt point = index == 1 && !joint.IsNull()
                               ? BRep_Tool::Pnt(joint)
                               : sample.point;
      along->SetValue(index, point);
      beside->SetValue(index, point.Translated(out * offset));
      parameters->SetValue(index, sample.along);
      ++index;
    }
    GeomAPI_Interpolate on(along, parameters, Standard_False,
                           Precision::Confusion());
    GeomAPI_Interpolate off(beside, parameters, Standard_False,
                            Precision::Confusion());
    on.Perform();
    off.Perform();
    if (!on.IsDone() || !off.IsDone()) {
      return false;
    }
    const Handle(Geom_BSplineCurve) &on_curve = on.Curve();
    const Handle(Geom_BSplineCurve) &off_curve = off.Curve();
    if (on_curve->NbPoles() != off_curve->NbPoles() ||
        on_curve->NbKnots() != off_curve->NbKnots()) {
      return false;
    }
    TColgp_Array2OfPnt poles(1, on_curve->NbPoles(), 1, 2);
    for (int i = 1; i <= on_curve->NbPoles(); ++i) {
      poles.SetValue(i, 1, on_curve->Pole(i));
      poles.SetValue(i, 2, off_curve->Pole(i));
    }
    TColStd_Array1OfReal v_knots(1, 2);
    v_knots.SetValue(1, 0.0);
    v_knots.SetValue(2, 1.0);
    TColStd_Array1OfInteger v_mults(1, 2);
    v_mults.Init(2);
    const Handle(Geom_BSplineSurface) surface = new Geom_BSplineSurface(
        poles, on_curve->Knots(), v_knots, on_curve->Multiplicities(), v_mults,
        on_curve->Degree(), 1);
    if (joint.IsNull()) {
      joint = BRepBuilderAPI_MakeVertex(along->Value(1));
    }
    const TopoDS_Vertex end = BRepBuilderAPI_MakeVertex(along->Value(count));
    BRepBuilderAPI_MakeEdge edge(
        new Geom2d_Line(gp_Pnt2d(0.0, 0.0), gp_Dir2d(1.0, 0.0)), surface, joint,
        end, parameters->Value(1), parameters->Value(count));
    if (!edge.IsDone() || !BRepLib::BuildCurves3d(edge.Edge())) {
      return false;
    }
    builder.Add(ribbon,
                BRepBuilderAPI_MakeFace(surface, Precision::Confusion()).Face());
    wire.Add(edge.Edge());
    if (!wire.IsDone()) {
      return false;
    }
    joint = end;
  }
  path = wire.Wire();
  return true;
}

// Scales by the rail's distance from the spine relative to that distance at the spine's start.
Handle(Law_Interpol) rail_law(const TopoDS_Wire &spine, const TopoDS_Wire &rail) {
  double length = 0.0;
  double min_radius = HUGE_VAL;
  const auto edges = sample_spine(spine, 0.0, length, min_radius);
  if (edges.empty() || length <= Precision::Confusion()) {
    return {};
  }
  std::vector<std::pair<double, double>> distances;
  for (const auto &samples : edges) {
    for (const SpineSample &sample : samples) {
      if (!distances.empty() &&
          sample.along - distances.back().first <= Precision::Confusion()) {
        continue;
      }
      const Handle(Geom_Plane) plane =
          new Geom_Plane(sample.point, gp_Dir(sample.tangent));
      double nearest = HUGE_VAL;
      for (TopExp_Explorer explorer(rail, TopAbs_EDGE); explorer.More();
           explorer.Next()) {
        double first = 0.0;
        double last = 0.0;
        const Handle(Geom_Curve) curve =
            BRep_Tool::Curve(TopoDS::Edge(explorer.Current()), first, last);
        if (curve.IsNull()) {
          continue;
        }
        GeomAPI_IntCS crossing(new Geom_TrimmedCurve(curve, first, last), plane);
        if (!crossing.IsDone()) {
          continue;
        }
        for (int i = 1; i <= crossing.NbPoints(); ++i) {
          nearest = std::min(nearest, crossing.Point(i).Distance(sample.point));
        }
      }
      if (nearest == HUGE_VAL) {
        return {};
      }
      distances.emplace_back(sample.along, nearest);
    }
  }
  const double start = distances.front().second;
  if (distances.size() < 2 || start <= Precision::Confusion()) {
    return {};
  }
  TColgp_Array1OfPnt2d points(1, static_cast<int>(distances.size()));
  int index = 1;
  for (const auto &[along, distance] : distances) {
    if (distance <= Precision::Confusion()) {
      return {};
    }
    points.SetValue(index++, gp_Pnt2d(along / length, distance / start));
  }
  Handle(Law_Interpol) law = new Law_Interpol();
  law->Set(points, Standard_False);
  return law;
}

// The largest distance from `point` to the wire, sampled along its edges.
double reach(const TopoDS_Wire &wire, const gp_Pnt &point) {
  double farthest = 0.0;
  for (TopExp_Explorer explorer(wire, TopAbs_EDGE); explorer.More();
       explorer.Next()) {
    BRepAdaptor_Curve curve(TopoDS::Edge(explorer.Current()));
    const double first = curve.FirstParameter();
    const double last = curve.LastParameter();
    for (int i = 0; i <= SAMPLES_PER_EDGE; ++i) {
      const double t = first + (last - first) * i / SAMPLES_PER_EDGE;
      farthest = std::max(farthest, curve.Value(t).Distance(point));
    }
  }
  return farthest;
}

void finish(PipeShell &shell) {
  for (const auto &pipe : shell.pipes) {
    pipe->Build();
    if (!pipe->IsDone() || !pipe->MakeSolid()) {
      shell.status = PipeShellStatus::Failed;
      return;
    }
  }
  shell.result = shell.pipes.front()->Shape();
  if (shell.pipes.size() > 1) {
    TopTools_ListOfShape objects;
    TopTools_ListOfShape tools;
    objects.Append(shell.result);
    for (size_t i = 1; i < shell.pipes.size(); ++i) {
      tools.Append(shell.pipes[i]->Shape());
    }
    shell.cut = std::make_shared<BRepAlgoAPI_Cut>();
    shell.cut->SetArguments(objects);
    shell.cut->SetTools(tools);
    shell.cut->Build();
    if (!shell.cut->IsDone()) {
      shell.status = PipeShellStatus::Failed;
      return;
    }
    shell.result = shell.cut->Shape();
  }
  shell.status = PipeShellStatus::Done;
}

// What `sub` of one pipe became in the result.
void carry(const PipeShell &shell, const TopoDS_Shape &sub,
           ShapeList &list) {
  if (!shell.cut) {
    list.shapes.push_back(Shape{sub});
    return;
  }
  const TopTools_ListOfShape &modified = shell.cut->Modified(sub);
  if (!modified.IsEmpty()) {
    for (const TopoDS_Shape &shape : modified) {
      list.shapes.push_back(Shape{shape});
    }
  } else if (!shell.cut->IsDeleted(sub)) {
    list.shapes.push_back(Shape{sub});
  }
}

Shape cap(const PipeShell &shell, bool last) {
  if (shell.status != PipeShellStatus::Done) {
    return Shape{};
  }
  try {
    const auto &pipe = shell.pipes.front();
    const TopoDS_Shape face = last ? pipe->LastShape() : pipe->FirstShape();
    if (face.IsNull()) {
      return Shape{};
    }
    ShapeList list;
    carry(shell, face, list);
    return list.shapes.size() == 1 ? list.shapes.front() : Shape{};
  } catch (const Standard_Failure &) {
    return Shape{};
  }
}

} // namespace

PipeShell PipeShell::sweep(const Face &profile, const Wire &spine,
                           bool parallel, Standard_Real twist,
                           Standard_Real taper) {
  PipeShell shell;
  try {
    if ((std::abs(twist) > Precision::Angular() ||
         std::abs(taper) > Precision::Angular()) &&
        BRep_Tool::IsClosed(spine.wire)) {
      shell.status = PipeShellStatus::ClosedSpine;
      return shell;
    }
    const auto wires = face_wires(profile.face);
    const bool at_end = at_spine_end(profile.face, spine.wire);
    TopoDS_Wire path = spine.wire;
    TopoDS_Compound ribbon;
    if (!(std::abs(twist) <= MAX_TWIST)) {
      return shell;
    }
    if (!parallel && std::abs(twist) > Precision::Angular() &&
        !twist_support(spine.wire, twist, path, ribbon)) {
      return shell;
    }
    Handle(Law_Linear) law;
    if (std::abs(taper) > Precision::Angular()) {
      const double length =
          GCPnts_AbscissaPoint::Length(BRepAdaptor_CompCurve(spine.wire));
      TopoDS_Vertex first, last;
      TopExp::Vertices(spine.wire, first, last);
      const double size =
          reach(wires.front(), BRep_Tool::Pnt(at_end ? last : first));
      if (size <= Precision::Confusion()) {
        return shell;
      }
      const double far_scale = 1.0 + length * std::tan(taper) / size;
      if (far_scale <= 1e-3) {
        shell.status = PipeShellStatus::TaperVanishes;
        return shell;
      }
      law = new Law_Linear();
      law->Set(0.0, at_end ? far_scale : 1.0, 1.0, at_end ? 1.0 : far_scale);
    }
    for (const TopoDS_Wire &wire : wires) {
      auto pipe = std::make_shared<BRepOffsetAPI_MakePipeShell>(path);
      if (parallel) {
        pipe->SetMode(gp_Ax2());
      } else if (!ribbon.IsNull()) {
        if (!pipe->SetMode(ribbon)) {
          return shell;
        }
      } else {
        pipe->SetMode(Standard_False);
      }
      if (law.IsNull()) {
        pipe->Add(wire);
      } else {
        pipe->SetLaw(wire, law);
      }
      shell.pipes.push_back(pipe);
    }
    finish(shell);
  } catch (const Standard_Failure &) {
    shell.status = PipeShellStatus::Failed;
  }
  return shell;
}

PipeShell PipeShell::guided(const Face &profile, const Wire &spine,
                            const Wire &guide, bool scale) {
  PipeShell shell;
  try {
    Handle(Law_Interpol) law;
    if (scale) {
      law = rail_law(spine.wire, guide.wire);
      if (law.IsNull()) {
        return shell;
      }
    }
    for (const TopoDS_Wire &wire : face_wires(profile.face)) {
      auto pipe = std::make_shared<BRepOffsetAPI_MakePipeShell>(spine.wire);
      pipe->SetMode(guide.wire, Standard_False, BRepFill_NoContact);
      if (law.IsNull()) {
        pipe->Add(wire);
      } else {
        pipe->SetLaw(wire, law);
      }
      shell.pipes.push_back(pipe);
    }
    finish(shell);
  } catch (const Standard_Failure &) {
    shell.status = PipeShellStatus::Failed;
  }
  return shell;
}

PipeShell PipeShell::loft(const ShapeList &sections, const Wire &spine) {
  PipeShell shell;
  if (sections.shapes.size() < 2) {
    return shell;
  }
  try {
    auto pipe = std::make_shared<BRepOffsetAPI_MakePipeShell>(spine.wire);
    pipe->SetMode(Standard_False);
    shell.reversed = at_spine_end(sections.shapes.front().shape, spine.wire);
    std::vector<TopoDS_Shape> ordered;
    for (const Shape &section : sections.shapes) {
      ordered.push_back(section.shape);
    }
    if (shell.reversed) {
      std::reverse(ordered.begin(), ordered.end());
    }
    for (const TopoDS_Shape &section : ordered) {
      pipe->Add(section);
    }
    shell.pipes.push_back(pipe);
    finish(shell);
  } catch (const Standard_Failure &) {
    shell.status = PipeShellStatus::Failed;
  }
  return shell;
}

Shape PipeShell::shape() const {
  return status == PipeShellStatus::Done ? Shape{result} : Shape{};
}

ShapeList PipeShell::generated(const Shape &profile_sub) const {
  ShapeList list;
  if (status != PipeShellStatus::Done) {
    return list;
  }
  try {
    for (const auto &pipe : pipes) {
      for (const TopoDS_Shape &face : pipe->Generated(profile_sub.shape)) {
        carry(*this, face, list);
      }
    }
  } catch (const Standard_Failure &) {
    list.shapes.clear();
  }
  return list;
}

Shape PipeShell::first_shape() const { return cap(*this, reversed); }

Shape PipeShell::last_shape() const { return cap(*this, !reversed); }

} // namespace occara::shape
