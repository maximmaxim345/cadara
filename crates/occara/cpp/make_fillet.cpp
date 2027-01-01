// Two fillets that meet at a corner end where their contact lines on the common face cross. Between two arcs these
// lines are circles, and the kernel can end the fillets at the wrong place, which breaks the solid:
// - Two circles cross twice. The kernel takes the point nearest to the end of a contact line, which it has stretched far
//   past the corner, or takes the right point a whole turn off.
// - Where they cross at less than about 11.5 degrees, its intersection of two circles gives a tiny segment in place of a
//   point, since its tolerance is fixed, and the fillet algorithm reads points only.
// So a corner the kernel would get wrong gets other ends for its contact lines, and ellipses with two equal radii where
// circles don't work. Such an ellipse is the same curve with the same parameters, but takes another intersection.
#include "make_fillet.hpp"
#include <BRep_Tool.hxx>
#include <ChFi3d_Builder_0.hxx>
#include <ChFiDS_FaceInterference.hxx>
#include <ChFiDS_Spine.hxx>
#include <ChFiDS_Stripe.hxx>
#include <ChFiDS_SurfData.hxx>
#include <ElCLib.hxx>
#include <Geom2dAdaptor_Curve.hxx>
#include <Geom2dInt_GInter.hxx>
#include <Geom2d_Circle.hxx>
#include <Geom2d_Curve.hxx>
#include <Geom2d_Ellipse.hxx>
#include <Geom2d_TrimmedCurve.hxx>
#include <Precision.hxx>
#include <TopAbs_State.hxx>
#include <TopExp_Explorer.hxx>
#include <TopOpeBRepBuild_HBuilder.hxx>
#include <TopOpeBRepDS_HDataStructure.hxx>
#include <TopoDS.hxx>
#include <array>
#include <cmath>
#include <optional>
#include <utility>
#include <vector>

namespace occara::shape {

namespace {

constexpr double TURN = 2.0 * M_PI;

occ::handle<Geom2d_Circle> circle_of(const occ::handle<Geom2d_Curve> &curve) {
  const auto trimmed = occ::down_cast<Geom2d_TrimmedCurve>(curve);
  return occ::down_cast<Geom2d_Circle>(trimmed.IsNull() ? curve : trimmed->BasisCurve());
}

occ::handle<Geom2d_Curve> as_ellipse(const occ::handle<Geom2d_Circle> &circle) {
  return new Geom2d_Ellipse(circle->Position(), circle->Radius(), circle->Radius());
}

// The two points where two circles cross, the one nearer to `corner` first.
std::optional<std::array<gp_Pnt2d, 2>> crossings(const Geom2d_Circle &a, const Geom2d_Circle &b,
                                                 const gp_Pnt2d &corner) {
  const double apart = a.Location().Distance(b.Location());
  const double r = a.Radius();
  const double s = b.Radius();
  if (apart < Precision::Confusion()) {
    return std::nullopt;
  }
  const double along = (apart * apart + r * r - s * s) / (2.0 * apart);
  if (std::abs(along) >= r) {
    return std::nullopt;
  }
  const gp_Vec2d ahead = gp_Vec2d(a.Location(), b.Location()) / apart;
  const gp_Vec2d aside = gp_Vec2d(-ahead.Y(), ahead.X()) * std::sqrt(r * r - along * along);
  const gp_Pnt2d foot = a.Location().Translated(ahead * along);
  std::array points{foot.Translated(aside), foot.Translated(-aside)};
  if (points[1].Distance(corner) < points[0].Distance(corner)) {
    std::swap(points[0], points[1]);
  }
  return points;
}

// The angle of `point` on `circle` nearest to `near`.
double angle_near(double about, const Geom2d_Circle &circle, const gp_Pnt2d &point) {
  const double angle = ElCLib::Parameter(circle.Circ2d(), point);
  return angle - TURN * std::round((angle - about) / TURN);
}

// The end of a contact line at the corner, and whether the line starts there.
struct End {
  double angle;
  bool starts;

  double nearest(double other) const {
    const double turned = other + (starts ? -TURN : TURN);
    return std::abs(turned - angle) < std::abs(other - angle) ? turned : other;
  }
};

// The angles on both contact lines that `ChFi3d_IntTraces` takes for the corner. It goes by the ends of the lines, which
// it has stretched far past the corner, and doesn't bring the second angle into the range of its line in one case.
std::optional<std::array<double, 2>> taken(const occ::handle<Geom2d_Curve> &a, const End &end_a,
                                           const occ::handle<Geom2d_Curve> &b, const End &end_b, const gp_Pnt2d &corner) {
  Geom2dInt_GInter found;
  found.Perform(Geom2dAdaptor_Curve(a), Geom2dAdaptor_Curve(b), Precision::PIntersection(), Precision::PIntersection());
  if (!found.IsDone() || found.NbPoints() == 0) {
    return std::nullopt;
  }
  gp_Pnt2d best = found.Point(1).Value();
  std::array angles{end_a.nearest(found.Point(1).ParamOnFirst()), end_b.nearest(found.Point(1).ParamOnSecond())};
  for (int i = 2; i <= found.NbPoints(); i++) {
    const IntRes2d_IntersectionPoint &next = found.Point(i);
    const double first = end_a.nearest(next.ParamOnFirst());
    if (std::abs(first - end_a.angle) < std::abs(angles[0] - end_a.angle)) {
      angles = {first, next.ParamOnSecond()};
      best = next.Value();
    } else if (corner.Distance(next.Value()) < corner.Distance(best)) {
      angles = {first, end_b.nearest(next.ParamOnSecond())};
      best = next.Value();
    }
  }
  return angles;
}

// Holds contact lines as ellipses while it lives, so a throw of the kernel also puts the circles back.
class CirclesAsEllipses {
public:
  CirclesAsEllipses() = default;
  CirclesAsEllipses(const CirclesAsEllipses &) = delete;
  CirclesAsEllipses &operator=(const CirclesAsEllipses &) = delete;

  ~CirclesAsEllipses() {
    for (const Swap &swap : swaps) {
      occ::handle<Geom2d_Curve> &line = contact_line(swap.fillet, swap.side);
      // The kernel may have given the fillet another line meanwhile.
      if (line == swap.ellipse) {
        line = swap.circle;
      }
    }
  }

  static occ::handle<Geom2d_Curve> &contact_line(const occ::handle<ChFiDS_SurfData> &fillet, int side) {
    return fillet->ChangeInterference(side).ChangePCurveOnFace();
  }

  void swap(const occ::handle<ChFiDS_SurfData> &fillet, int side) {
    occ::handle<Geom2d_Curve> &line = contact_line(fillet, side);
    const occ::handle<Geom2d_Circle> circle = circle_of(line);
    if (circle.IsNull()) {
      return;
    }
    const occ::handle<Geom2d_Curve> ellipse = as_ellipse(circle);
    swaps.push_back(Swap{fillet, side, line, ellipse});
    line = ellipse;
  }

private:
  struct Swap {
    occ::handle<ChFiDS_SurfData> fillet;
    int side;
    occ::handle<Geom2d_Curve> circle;
    occ::handle<Geom2d_Curve> ellipse;
  };
  std::vector<Swap> swaps;
};

} // namespace

void ArcCornerFillet::PerformTwoCorner(const int index) {
  CirclesAsEllipses ellipses;
  const NCollection_List<occ::handle<ChFiDS_Stripe>> &stripes = myVDataMap(index);
  const TopoDS_Vertex &vertex = myVDataMap.FindKey(index);
  const occ::handle<ChFiDS_Stripe> &first = stripes.First();
  const occ::handle<ChFiDS_Stripe> &second = stripes.Last();
  int first_sense = 0;
  int second_sense = -1;
  const int first_at = ChFi3d_IndexOfSurfData(vertex, first, first_sense);
  const int second_at = first == second ? second->SetOfSurfData()->Length()
                                        : ChFi3d_IndexOfSurfData(vertex, second, second_sense);
  const occ::handle<ChFiDS_SurfData> &a = first->SetOfSurfData()->Value(first_at);
  const occ::handle<ChFiDS_SurfData> &b = second->SetOfSurfData()->Value(second_at);
  for (const auto [i, j] : {std::array{1, 1}, std::array{1, 2}, std::array{2, 1}, std::array{2, 2}}) {
    if (a->Index(i) != b->Index(j)) {
      continue;
    }
    const occ::handle<Geom2d_Circle> line = circle_of(CirclesAsEllipses::contact_line(a, i));
    const occ::handle<Geom2d_Circle> other = circle_of(CirclesAsEllipses::contact_line(b, j));
    if (line.IsNull() || other.IsNull()) {
      continue;
    }
    const gp_Pnt2d corner = BRep_Tool::Parameters(vertex, TopoDS::Face(myDS->Shape(a->Index(i))));
    const auto points = crossings(*line, *other, corner);
    if (!points) {
      continue;
    }
    ChFiDS_FaceInterference &contact_a = a->ChangeInterference(i);
    ChFiDS_FaceInterference &contact_b = b->ChangeInterference(j);
    const auto middle = [](const ChFiDS_FaceInterference &c) { return (c.FirstParameter() + c.LastParameter()) / 2.0; };
    const double on_a = angle_near(middle(contact_a), *line, (*points)[0]);
    const double on_b = angle_near(middle(contact_b), *other, (*points)[0]);
    const auto right = [&](const std::optional<std::array<double, 2>> &angles) {
      return angles && std::abs((*angles)[0] - on_a) < Precision::Confusion() &&
             std::abs((*angles)[1] - on_b) < Precision::Confusion();
    };
    const End now_a{contact_a.Parameter(first_sense == 1), first_sense == 1};
    const End now_b{contact_b.Parameter(second_sense == 1), second_sense == 1};
    if (right(taken(line, now_a, other, now_b, corner))) {
      continue;
    }
    const std::array<occ::handle<Geom2d_Curve>, 2> lines{occ::handle<Geom2d_Curve>(line), as_ellipse(line)};
    const std::array<occ::handle<Geom2d_Curve>, 2> others{occ::handle<Geom2d_Curve>(other), as_ellipse(other)};
    const auto settle = [&](double end) {
      for (const auto [m, n] : {std::array{0, 0}, std::array{1, 0}, std::array{0, 1}, std::array{1, 1}}) {
        if (!right(taken(lines[m], End{end, now_a.starts}, others[n], End{on_b, now_b.starts}, corner))) {
          continue;
        }
        contact_a.SetParameter(end, now_a.starts);
        contact_b.SetParameter(on_b, now_b.starts);
        if (m == 1) {
          ellipses.swap(a, i);
        }
        if (n == 1) {
          ellipses.swap(b, j);
        }
        return true;
      }
      return false;
    };
    // With the end at the far point, the kernel takes the near one by its distance to the corner.
    if (!settle(on_a)) {
      settle(angle_near(on_a, *line, (*points)[1]));
    }
  }
  ChFi3d_FilBuilder::PerformTwoCorner(index);
}

MakeFillet::MakeFillet(const TopoDS_Shape &shape) : builder(shape) {}

void MakeFillet::Add(double radius, const TopoDS_Edge &edge) {
  builder.Add(edge);
  int index = 0;
  const int contour = builder.Contains(edge, index);
  if (contour != 0) {
    builder.SetRadius(gp_XY(0.0, radius), contour, index);
    builder.SetRadius(gp_XY(1.0, radius), contour, index);
  }
}

void MakeFillet::Build(const Message_ProgressRange & /*range*/) {
  builder.Compute();
  if (!builder.IsDone()) {
    return;
  }
  Done();
  myShape = builder.Shape();
  for (TopExp_Explorer faces(myShape, TopAbs_FACE); faces.More(); faces.Next()) {
    result_faces.Add(faces.Current());
  }
}

const NCollection_List<TopoDS_Shape> &MakeFillet::Generated(const TopoDS_Shape &sub) { return builder.Generated(sub); }

const NCollection_List<TopoDS_Shape> &MakeFillet::Modified(const TopoDS_Shape &sub) {
  myGenerated.Clear();
  for (const TopAbs_State state : {TopAbs_OUT, TopAbs_IN, TopAbs_ON}) {
    if (builder.Builder()->IsSplit(sub, state)) {
      for (const TopoDS_Shape &split : builder.Builder()->Splits(sub, state)) {
        myGenerated.Append(split);
      }
    }
  }
  return myGenerated;
}

bool MakeFillet::IsDeleted(const TopoDS_Shape &sub) {
  return !(result_faces.Contains(sub) || builder.Builder()->IsSplit(sub, TopAbs_OUT) ||
           builder.Builder()->IsSplit(sub, TopAbs_IN) || builder.Builder()->IsSplit(sub, TopAbs_ON));
}

int MakeFillet::NbEdges(int contour) const { return builder.Value(contour)->NbEdges(); }

const TopoDS_Edge &MakeFillet::Edge(int contour, int index) const { return builder.Value(contour)->Edges(index); }

} // namespace occara::shape
