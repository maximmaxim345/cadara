#include "pipe_shell.hpp"
#include <Adaptor3d_CurveOnSurface.hxx>
#include <BRepAdaptor_CompCurve.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepLib.hxx>
#include <BRep_Builder.hxx>
#include <Extrema_ExtPC.hxx>
#include <Geom2dAdaptor_Curve.hxx>
#include <Geom2d_Line.hxx>
#include <GeomAdaptor_Surface.hxx>
#include <GeomLib.hxx>
#include <Geom_CylindricalSurface.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_BSplineSurface.hxx>
#include <NCollection_Array1.hxx>
#include <NCollection_HArray1.hxx>
#include <NCollection_Array2.hxx>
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
#include <Standard_Failure.hxx>
#include <TopExp.hxx>
#include <NCollection_List.hxx>
#include <algorithm>
#include <cmath>
#include <optional>
#include <utility>

namespace occara::shape {

namespace {

constexpr int SAMPLES_PER_EDGE = 24;
constexpr double SAMPLES_PER_TURN = 16.0;
constexpr double MAX_TWIST = 100.0 * 2.0 * M_PI;
constexpr double MAX_COIL_TURNS = 1000.0;
constexpr double COIL_TOLERANCE = 1e-6;
// Below the sweep's default of 11, a coil's faces mesh into fewer triangles.
constexpr int COIL_MAX_DEGREE = 9;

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
    Handle(NCollection_HArray1<gp_Pnt>) along = new NCollection_HArray1<gp_Pnt>(1, count);
    Handle(NCollection_HArray1<gp_Pnt>) beside = new NCollection_HArray1<gp_Pnt>(1, count);
    Handle(NCollection_HArray1<double>) parameters =
        new NCollection_HArray1<double>(1, count);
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
    GeomAPI_Interpolate on(along, parameters, false,
                           Precision::Confusion());
    GeomAPI_Interpolate off(beside, parameters, false,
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
    NCollection_Array2<gp_Pnt> poles(1, on_curve->NbPoles(), 1, 2);
    for (int i = 1; i <= on_curve->NbPoles(); ++i) {
      poles.SetValue(i, 1, on_curve->Pole(i));
      poles.SetValue(i, 2, off_curve->Pole(i));
    }
    NCollection_Array1<double> v_knots(1, 2);
    v_knots.SetValue(1, 0.0);
    v_knots.SetValue(2, 1.0);
    NCollection_Array1<int> v_mults(1, 2);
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

// The helix as one edge per turn, each a line on the unrolled cylinder approximated in 3D,
// since one approximation along many turns drifts from the helix.
bool helix(const gp_Ax3 &frame, double radius, double pitch, double turns,
           TopoDS_Wire &spine) {
  const Handle(Geom_CylindricalSurface) cylinder =
      new Geom_CylindricalSurface(frame, radius);
  const Handle(GeomAdaptor_Surface) surface = new GeomAdaptor_Surface(cylinder);
  const Handle(Geom2d_Line) line =
      new Geom2d_Line(gp_Pnt2d(0.0, 0.0), gp_Dir2d(2.0 * M_PI, pitch));
  const double per_turn = std::hypot(2.0 * M_PI, pitch);
  const auto at = [&](double turn) {
    return cylinder->Value(2.0 * M_PI * turn, pitch * turn);
  };
  BRepBuilderAPI_MakeWire wire;
  TopoDS_Vertex start = BRepBuilderAPI_MakeVertex(at(0.0));
  const int count = static_cast<int>(std::ceil(turns - Precision::Confusion()));
  for (int i = 0; i < count; ++i) {
    const double last = std::min(turns, i + 1.0);
    Adaptor3d_CurveOnSurface on(
        new Geom2dAdaptor_Curve(line, i * per_turn, last * per_turn), surface);
    Handle(Geom_Curve) curve;
    double deviation = 0.0;
    double average = 0.0;
    GeomLib::BuildCurve3d(COIL_TOLERANCE, on, i * per_turn, last * per_turn,
                          curve, deviation, average, GeomAbs_C2, 14, 30);
    if (curve.IsNull() || deviation > COIL_TOLERANCE * std::max(1.0, radius)) {
      return false;
    }
    const TopoDS_Vertex end = BRepBuilderAPI_MakeVertex(at(last));
    BRepBuilderAPI_MakeEdge edge(curve, start, end);
    if (!edge.IsDone()) {
      return false;
    }
    wire.Add(edge.Edge());
    if (!wire.IsDone()) {
      return false;
    }
    start = end;
  }
  spine = wire.Wire();
  return true;
}

// Scales by the rail's distance from the spine relative to that distance at the spine's start, or its end for `from_end`.
Handle(Law_Interpol) rail_law(const TopoDS_Wire &spine, const TopoDS_Wire &rail, bool from_end) {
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
  if (distances.size() < 2) {
    return {};
  }
  const double own = (from_end ? distances.back() : distances.front()).second;
  if (own <= Precision::Confusion()) {
    return {};
  }
  NCollection_Array1<gp_Pnt2d> points(1, static_cast<int>(distances.size()));
  int index = 1;
  for (const auto &[along, distance] : distances) {
    if (distance <= Precision::Confusion()) {
      return {};
    }
    points.SetValue(index++, gp_Pnt2d(along / length, distance / own));
  }
  Handle(Law_Interpol) law = new Law_Interpol();
  law->Set(points, false);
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
    NCollection_List<TopoDS_Shape> objects;
    NCollection_List<TopoDS_Shape> tools;
    objects.Append(shell.result);
    for (size_t i = 1; i < shell.pipes.size(); ++i) {
      tools.Append(shell.pipes[i]->Shape());
    }
    for (const TopoDS_Shape &tool : tools) {
      if (!is_within_reach(tool)) {
        shell.status = PipeShellStatus::Failed;
        return;
      }
    }
    if (!is_within_reach(shell.result)) {
      shell.status = PipeShellStatus::Failed;
      return;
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
  const NCollection_List<TopoDS_Shape> &modified = shell.cut->Modified(sub);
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
                           bool parallel, double twist,
                           double taper) {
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
        pipe->SetMode(false);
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
                            const Wire &guide, bool scale, bool from_profile) {
  PipeShell shell;
  try {
    Handle(Law_Interpol) law;
    if (scale) {
      law = rail_law(spine.wire, guide.wire, from_profile && at_spine_end(profile.face, spine.wire));
      if (law.IsNull()) {
        return shell;
      }
    }
    for (const TopoDS_Wire &wire : face_wires(profile.face)) {
      auto pipe = std::make_shared<BRepOffsetAPI_MakePipeShell>(spine.wire);
      pipe->SetMode(guide.wire, false, BRepFill_NoContact);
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

PipeShell PipeShell::coil(const Face &profile, const geom::Axis &axis,
                          const geom::Direction &start, double radius,
                          double pitch, double turns) {
  PipeShell shell;
  try {
    const bool sized = radius > Precision::Confusion() &&
                       pitch > Precision::Confusion() &&
                       turns > Precision::Confusion() &&
                       turns <= MAX_COIL_TURNS && std::isfinite(radius) &&
                       std::isfinite(pitch);
    const gp_Dir &along = axis.axis.Direction();
    if (!sized || along.IsParallel(start.direction, Precision::Angular())) {
      return shell;
    }
    TopoDS_Wire spine;
    if (!helix(gp_Ax3(axis.axis.Location(), along, start.direction), radius,
               pitch, turns, spine)) {
      return shell;
    }
    for (const TopoDS_Wire &wire : face_wires(profile.face)) {
      auto pipe = std::make_shared<BRepOffsetAPI_MakePipeShell>(spine);
      // A fixed binormal keeps the section's angle to the axis, so it never twists.
      pipe->SetMode(along);
      pipe->SetMaxDegree(COIL_MAX_DEGREE);
      pipe->Add(wire);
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
    pipe->SetMode(false);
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

SpineEnd SpineEnd::by(const TopoDS_Wire &spine, const gp_Pnt &point) {
  // An end is only the nearest place where no other one is, however little further that lies by rounding.
  constexpr double END_LAST = 1e-9;
  double nearest = HUGE_VAL;
  double along = 0.0;
  double length = 0.0;
  std::optional<std::pair<gp_Pnt, gp_Vec>> first;
  std::pair<gp_Pnt, gp_Vec> last;
  for (BRepTools_WireExplorer explorer(spine); explorer.More(); explorer.Next()) {
    const BRepAdaptor_Curve curve(explorer.Current());
    const bool reversed = explorer.Current().Orientation() == TopAbs_REVERSED;
    const double from = reversed ? curve.LastParameter() : curve.FirstParameter();
    const double to = reversed ? curve.FirstParameter() : curve.LastParameter();
    const auto end_at = [&](double at) {
      std::pair<gp_Pnt, gp_Vec> end;
      curve.D1(at, end.first, end.second);
      if (end.second.Magnitude() > gp::Resolution()) {
        end.second.Normalize();
      }
      return end;
    };
    const auto place = [&](double at, double off) {
      if (off < nearest) {
        nearest = off;
        along = length + GCPnts_AbscissaPoint::Length(curve, std::min(from, at), std::max(from, at));
      }
    };
    const Extrema_ExtPC extrema(point, curve);
    for (int i = 1; extrema.IsDone() && i <= extrema.NbExt(); ++i) {
      place(extrema.Point(i).Parameter(), std::sqrt(extrema.SquareDistance(i)));
    }
    place(from, curve.Value(from).Distance(point) + END_LAST);
    place(to, curve.Value(to).Distance(point) + END_LAST);
    if (!first) {
      first = end_at(from);
    }
    last = end_at(to);
    length += GCPnts_AbscissaPoint::Length(curve);
  }
  if (!first) {
    return {0.0, point};
  }
  const auto &[end, direction] = along < length - along ? *first : last;
  const double rest = gp_Vec(point, end).Dot(direction);
  return {std::max(0.0, std::min(along, length - along)), point.Translated(direction * rest)};
}

} // namespace occara::shape
