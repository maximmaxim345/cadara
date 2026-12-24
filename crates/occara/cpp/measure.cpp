#include "shape.hpp"
#include <BRepAdaptor_Surface.hxx>
#include <BRep_Tool.hxx>
#include <Geom2dAdaptor_Curve.hxx>
#include <Geom2d_Line.hxx>
#include <NCollection_Array1.hxx>
#include <Poly_Triangulation.hxx>
#include <Precision.hxx>
#include <Standard_Failure.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Vertex.hxx>
#include <gp_Pnt.hxx>
#include <gp_Vec.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <limits>
#include <numbers>
#include <vector>

// `BRepGProp` takes a fixed number of points on each face, or splits it only at some of the knots of its
// surface and its boundary, and misses the volume of a coil cut across its wire by up to a tenth without
// noticing. This splits a face at the knots of its surface and of its outline, and halves what has not settled.
// Only the halving finds where a curved outline crosses a knot of the surface.
namespace occara::shape {

namespace {

// A point between -1 and 1 of the Gauss-Kronrod rule of 7 and 15 points, whose two sums tell the error.
struct Node {
  double at;
  double weight;
  double coarse;
};

constexpr std::array<Node, 15> NODES{{
    {-0.991455371120812639206854697526329, 0.022935322010529224963732008058970, 0.0},
    {-0.949107912342758524526189684047851, 0.063092092629978553290700663189204, 0.129484966168869693270611432679082},
    {-0.864864423359769072789712788640926, 0.104790010322250183839876322541518, 0.0},
    {-0.741531185599394439863864773280788, 0.140653259715525918745189590510238, 0.279705391489276667901467771423780},
    {-0.586087235467691130294144691693013, 0.169004726639267902826583426598550, 0.0},
    {-0.405845151377397166906606412076961, 0.190350578064785409913256402421014, 0.381830050505118944950369775488975},
    {-0.207784955007898467600689403773245, 0.204432940075298892414161999234649, 0.0},
    {0.0, 0.209482141084727828012999174891714, 0.417959183673469387755102040816327},
    {0.207784955007898467600689403773245, 0.204432940075298892414161999234649, 0.0},
    {0.405845151377397166906606412076961, 0.190350578064785409913256402421014, 0.381830050505118944950369775488975},
    {0.586087235467691130294144691693013, 0.169004726639267902826583426598550, 0.0},
    {0.741531185599394439863864773280788, 0.140653259715525918745189590510238, 0.279705391489276667901467771423780},
    {0.864864423359769072789712788640926, 0.104790010322250183839876322541518, 0.0},
    {0.949107912342758524526189684047851, 0.063092092629978553290700663189204, 0.129484966168869693270611432679082},
    {0.991455371120812639206854697526329, 0.022935322010529224963732008058970, 0.0},
}};

// Four of the eight points of the Gauss rule with their weights, the others lie opposite.
constexpr std::array<std::array<double, 2>, 4> EIGHT{{
    {0.183434642495649804939476142360184, 0.362683783378361982965150449277196},
    {0.525532409916328985817739049189246, 0.313706645877887287337962201986601},
    {0.796666477413626739591553936475830, 0.222381034453374470544355994426241},
    {0.960289856497536231683560868569473, 0.101228536290376259152531354309962},
}};

// The area, the volume and either the first moments of the volume or the sum of the normals.
using Sums = std::array<double, 5>;

// An integral and how far off it may be.
struct Integral {
  Sums value{};
  Sums off{};

  void add(const Integral &other, double factor = 1.0) {
    for (std::size_t i = 0; i < value.size(); ++i) {
      value[i] += factor * other.value[i];
      off[i] += std::abs(factor) * other.off[i];
    }
  }

  bool within(const Sums &tolerance) const {
    for (std::size_t i = 0; i < off.size(); ++i) {
      if (off[i] > tolerance[i]) {
        return false;
      }
    }
    return true;
  }
};

// The integral of `f`, which adds `factor` times its value at a point to a sum, by one rule.
template <class F> Integral rule(double from, double to, F f) {
  const double middle = (from + to) / 2.0;
  const double half = (to - from) / 2.0;
  Integral fine;
  Integral coarse;
  for (const Node &node : NODES) {
    Integral at;
    f(middle + half * node.at, at);
    fine.add(at, half * node.weight);
    if (node.coarse != 0.0) {
      coarse.add(at, half * node.coarse);
    }
  }
  for (std::size_t i = 0; i < fine.off.size(); ++i) {
    fine.off[i] += std::abs(fine.value[i] - coarse.value[i]);
  }
  return fine;
}

struct MeasuredFace {
  BRepAdaptor_Surface surface;
  std::vector<double> knots_u;
  std::vector<double> knots_v;
  // Where the integrals along u start, on the boundary so a side of a rectangle there costs nothing.
  double start_u = 0.0;
  // Of its share of the volume, 0 for a face inside the solid.
  double side = 1.0;
};

// A piece of a face's boundary without a knot inside.
struct Panel {
  std::size_t face;
  Geom2dAdaptor_Curve boundary;
  double first;
  double last;
  double sign;
};

template <class Adaptor> std::vector<double> curve_knots(const Adaptor &curve) {
  NCollection_Array1<double> at(1, curve.NbIntervals(GeomAbs_CN) + 1);
  curve.Intervals(at, GeomAbs_CN);
  return {at.begin(), at.end()};
}

// Adds knots so none are further apart than `most`.
std::vector<double> within(const std::vector<double> &knots, double most) {
  std::vector<double> out{knots.front()};
  for (std::size_t i = 1; i < knots.size(); ++i) {
    const double from = knots[i - 1];
    const double span = knots[i] - from;
    const int parts = std::max(1, static_cast<int>(std::ceil(span / most - 1e-9)));
    for (int part = 1; part <= parts; ++part) {
      out.push_back(from + span * part / parts);
    }
  }
  return out;
}

constexpr double QUARTER = std::numbers::pi / 2.0;

// Whether each line along u is an arc.
bool is_round(GeomAbs_SurfaceType type) {
  return type == GeomAbs_Cylinder || type == GeomAbs_Cone || type == GeomAbs_Sphere || type == GeomAbs_Torus;
}

std::vector<double> surface_knots_u(const BRepAdaptor_Surface &surface) {
  NCollection_Array1<double> at(1, surface.NbUIntervals(GeomAbs_CN) + 1);
  surface.UIntervals(at, GeomAbs_CN);
  std::vector<double> knots(at.begin(), at.end());
  switch (surface.GetType()) {
  case GeomAbs_Cylinder:
  case GeomAbs_Cone:
  case GeomAbs_Sphere:
  case GeomAbs_Torus:
  case GeomAbs_SurfaceOfRevolution:
    return within(knots, QUARTER);
  default:
    return knots;
  }
}

std::vector<double> surface_knots_v(const BRepAdaptor_Surface &surface) {
  NCollection_Array1<double> at(1, surface.NbVIntervals(GeomAbs_CN) + 1);
  surface.VIntervals(at, GeomAbs_CN);
  return {at.begin(), at.end()};
}

class Integrator {
public:
  explicit Integrator(const TopoDS_Shape &shape) {
    solid = TopExp_Explorer(shape, TopAbs_SOLID).More();
    // Boundaries that don't quite meet weigh by their distance from here, so it lies in the middle.
    gp_XYZ sum;
    int count = 0;
    for (TopExp_Explorer at(shape, TopAbs_VERTEX); at.More(); at.Next()) {
      sum += BRep_Tool::Pnt(TopoDS::Vertex(at.Current())).XYZ();
      ++count;
    }
    reference = gp_Pnt(sum / std::max(count, 1));
    for (TopExp_Explorer at(shape, TopAbs_FACE); at.More(); at.Next()) {
      add(TopoDS::Face(at.Current()));
    }
  }

  // Measures `face` alone from `origin`, with the sum of its normals in place of the moments.
  Integrator(const TopoDS_Face &face, const gp_XYZ &origin) : reference(origin), solid(true), normals(true) {
    add(TopoDS::Face(face.Oriented(TopAbs_FORWARD)));
  }

  Sums total() {
    std::vector<Integral> parts;
    Sums rough = triangles;
    Sums anywhere;
    anywhere.fill(std::numeric_limits<double>::infinity());
    for (const Panel &panel : panels) {
      parts.push_back(along(panel, panel.first, panel.last, anywhere));
      for (std::size_t i = 0; i < rough.size(); ++i) {
        rough[i] += parts.back().value[i];
      }
    }
    // The area of a sliver no wider than the kernel's precision is only rounding, which never settles.
    const double area = std::max(std::abs(rough[0]), Precision::Confusion());
    const double size = std::sqrt(area);
    // The volume of a thin body is far smaller, but no finer than its points are. A face alone has none to go by.
    const double volume = std::max(std::abs(rough[1]), (normals ? 1.0 : 1e-4) * area * size);
    const double other = normals ? area : volume * size;
    Sums tolerance{area, volume, other, other, other};
    for (double &each : tolerance) {
      each *= 1e-8;
    }
    Sums sum = triangles;
    for (std::size_t at = 0; at < panels.size(); ++at) {
      const Panel &panel = panels[at];
      if (!parts[at].within(tolerance)) {
        points = 0;
        parts[at] = settled(panel.first, panel.last, tolerance, [&](double first, double last) {
          return along(panel, first, last, tolerance);
        });
      }
      for (std::size_t i = 0; i < sum.size(); ++i) {
        sum[i] += parts[at].value[i];
      }
    }
    return sum;
  }

  bool has_solid() const { return solid; }
  const gp_Pnt &origin() const { return reference; }

private:
  // The integral by `whole(from, to)`, halved until it is within `tolerance`.
  template <class F>
  Integral settled(double from, double to, const Sums &tolerance, F whole, int depth = 0) const {
    constexpr int DEEPEST = 14;
    // Halving across an outline halves along it each time, which could go on for hours.
    constexpr int MOST_POINTS = 500'000;
    Integral found = whole(from, to);
    if (depth == DEEPEST || points > MOST_POINTS || found.within(tolerance)) {
      return found;
    }
    const double middle = (from + to) / 2.0;
    found = settled(from, middle, tolerance, whole, depth + 1);
    found.add(settled(middle, to, tolerance, whole, depth + 1));
    return found;
  }

  // The triangles of a face without a surface, as in a STEP file that holds nothing else.
  void add_triangles(const TopoDS_Face &face) {
    TopLoc_Location location;
    const Handle(Poly_Triangulation) &mesh = BRep_Tool::Triangulation(face, location);
    if (mesh.IsNull()) {
      return;
    }
    const auto arm = [&](int node) {
      return mesh->Node(node).Transformed(location.Transformation()).XYZ() - reference.XYZ();
    };
    const double side = side_of(face);
    for (int i = 1; i <= mesh->NbTriangles(); ++i) {
      int nodes[3];
      mesh->Triangle(i).Get(nodes[0], nodes[1], nodes[2]);
      const gp_XYZ a = arm(nodes[0]);
      const gp_XYZ b = arm(nodes[1]);
      const gp_XYZ c = arm(nodes[2]);
      triangles[0] += (b - a).Crossed(c - a).Modulus() / 2.0;
      if (solid) {
        const double cone = side * a.Dot(b.Crossed(c)) / 6.0;
        const gp_XYZ moment = (a + b + c) * (cone / 4.0);
        triangles[1] += cone;
        triangles[2] += moment.X();
        triangles[3] += moment.Y();
        triangles[4] += moment.Z();
      }
    }
  }

  static double side_of(const TopoDS_Face &face) {
    return face.Orientation() == TopAbs_FORWARD ? 1.0 : face.Orientation() == TopAbs_REVERSED ? -1.0 : 0.0;
  }

  void add(const TopoDS_Face &face) {
    if (BRep_Tool::Surface(face).IsNull()) {
      add_triangles(face);
      return;
    }
    const std::size_t index = faces.size();
    MeasuredFace measured;
    measured.surface.Initialize(face, true);
    measured.knots_u = surface_knots_u(measured.surface);
    measured.knots_v = surface_knots_v(measured.surface);
    measured.side = side_of(face);
    const std::vector<Side> sides = sides_of(TopoDS::Face(face.Oriented(TopAbs_FORWARD)));
    if (!sides.empty()) {
      measured.start_u = sides.front().from.X();
    }
    for (const Side &side : sides) {
      add_boundary(index, measured, side.curve, side.sign);
      // The next edge may start a little beside the end of this one, which the outline crosses straight.
      const gp_Pnt2d &next = std::min_element(sides.begin(), sides.end(), [&](const Side &a, const Side &b) {
                               return a.from.SquareDistance(side.to) < b.from.SquareDistance(side.to);
                             })->from;
      if (std::abs(next.Y() - side.to.Y()) > measured.surface.VResolution(Precision::Confusion())) {
        const Handle(Geom2d_Curve) gap = new Geom2d_Line(side.to, gp_Dir2d(gp_Vec2d(side.to, next)));
        add_boundary(index, measured, Geom2dAdaptor_Curve(gap, 0.0, side.to.Distance(next)), 1.0);
      }
    }
    if (sides.empty()) {
      const BRepAdaptor_Surface &surface = measured.surface;
      const double low = surface.FirstVParameter();
      measured.start_u = surface.FirstUParameter();
      const Handle(Geom2d_Curve) end = new Geom2d_Line(gp_Pnt2d(surface.LastUParameter(), low), gp_Dir2d(0.0, 1.0));
      add_boundary(index, measured, Geom2dAdaptor_Curve(end, 0.0, surface.LastVParameter() - low), 1.0);
    }
    faces.push_back(std::move(measured));
  }

  // An edge on a face, from one end to the other along the outline.
  struct Side {
    Geom2dAdaptor_Curve curve;
    double sign;
    gp_Pnt2d from;
    gp_Pnt2d to;
  };

  static std::vector<Side> sides_of(const TopoDS_Face &face) {
    std::vector<Side> sides;
    for (TopExp_Explorer at(face, TopAbs_EDGE); at.More(); at.Next()) {
      const TopoDS_Edge &edge = TopoDS::Edge(at.Current());
      const bool forward = edge.Orientation() == TopAbs_FORWARD;
      if (!forward && edge.Orientation() != TopAbs_REVERSED) {
        continue;
      }
      double first = 0.0;
      double last = 0.0;
      const Handle(Geom2d_Curve) curve = BRep_Tool::CurveOnSurface(edge, face, first, last);
      if (curve.IsNull()) {
        throw Standard_Failure("An edge has no curve on its face");
      }
      const Geom2dAdaptor_Curve side(curve, first, last);
      sides.push_back({side, forward ? 1.0 : -1.0, side.Value(forward ? first : last), side.Value(forward ? last : first)});
    }
    return sides;
  }

  void add_boundary(std::size_t index, const MeasuredFace &face, const Geom2dAdaptor_Curve &boundary, double sign) {
    const double first = boundary.FirstParameter();
    const double last = boundary.LastParameter();
    std::vector<double> knots;
    switch (boundary.GetType()) {
    case GeomAbs_Line: {
      const gp_Lin2d line = boundary.Line();
      const double rise = line.Direction().Y();
      if (std::abs(rise) < 1e-12 ||
          (std::abs(line.Direction().X()) < 1e-12 && line.Location().X() == face.start_u)) {
        return;
      }
      knots.push_back(first);
      for (const double knot : face.knots_v) {
        const double at = (knot - line.Location().Y()) / rise;
        if (at > first && at < last) {
          knots.push_back(at);
        }
      }
      knots.push_back(last);
      std::sort(knots.begin(), knots.end());
      break;
    }
    case GeomAbs_Circle:
    case GeomAbs_Ellipse:
      knots = within({first, last}, QUARTER);
      break;
    default:
      knots = curve_knots(boundary);
    }
    for (std::size_t i = 1; i < knots.size(); ++i) {
      if (knots[i] > knots[i - 1]) {
        panels.push_back({index, boundary, knots[i - 1], knots[i], sign});
      }
    }
  }

  // The integral of the face between `start_u` and the boundary, over a stretch of the boundary.
  Integral along(const Panel &panel, double first, double last, const Sums &tolerance) const {
    const MeasuredFace &face = faces[panel.face];
    Sums inner = tolerance;
    for (double &each : inner) {
      each /= face.knots_v.back() - face.knots_v.front();
    }
    return rule(first, last, [&](double t, Integral &sum) {
      gp_Pnt2d at;
      gp_Vec2d move;
      panel.boundary.D1(t, at, move);
      const double factor = panel.sign * move.Y();
      if (factor != 0.0) {
        sum.add(across(face, at.X(), at.Y(), inner), factor);
      }
    });
  }

  Integral across(const MeasuredFace &face, double end_u, double v, const Sums &tolerance) const {
    const auto at = [&](double u, Integral &sum) { add_point(face, u, v, 1.0, sum); };
    Integral sum;
    if (face.surface.GetType() == GeomAbs_Plane) {
      // Nothing on a plane is more than linear along u, so two points are exact.
      const double middle = (face.start_u + end_u) / 2.0;
      const double half = (end_u - face.start_u) / 2.0;
      for (const double side : {-half, half}) {
        add_point(face, middle + side * std::numbers::inv_sqrt3, v, half, sum);
      }
      return sum;
    }
    const double low = std::min(face.start_u, end_u);
    const double high = std::max(face.start_u, end_u);
    const bool round = is_round(face.surface.GetType());
    const auto span = [&](double from, double to) {
      if (round) {
        // Up to three turns of a sine per turn, which eight points take over a quarter to twelve digits.
        const double middle = (from + to) / 2.0;
        const double half = (to - from) / 2.0;
        Integral part;
        for (const auto &[off, weight] : EIGHT) {
          add_point(face, middle - half * off, v, half * weight, part);
          add_point(face, middle + half * off, v, half * weight, part);
        }
        return part;
      }
      return settled(from, to, tolerance, [&](double a, double b) { return rule(a, b, at); });
    };
    double from = low;
    for (auto knot = std::upper_bound(face.knots_u.begin(), face.knots_u.end(), low);
         knot != face.knots_u.end() && *knot < high; ++knot) {
      sum.add(span(from, *knot));
      from = *knot;
    }
    sum.add(span(from, high));
    Integral signed_sum;
    signed_sum.add(sum, end_u < face.start_u ? -1.0 : 1.0);
    return signed_sum;
  }

  void add_point(const MeasuredFace &face, double u, double v, double weight, Integral &sum) const {
    ++points;
    gp_Pnt point;
    gp_Vec along_u;
    gp_Vec along_v;
    face.surface.D1(u, v, point, along_u, along_v);
    const gp_Vec normal = along_u.Crossed(along_v);
    sum.value[0] += weight * normal.Magnitude();
    if (solid && face.side != 0.0) {
      const gp_Vec arm(reference, point);
      const double cone = weight * face.side * arm.Dot(normal) / 3.0;
      const gp_Vec other = normals ? weight * normal : arm * (cone * 0.75);
      sum.value[1] += cone;
      sum.value[2] += other.X();
      sum.value[3] += other.Y();
      sum.value[4] += other.Z();
    }
  }

  std::vector<MeasuredFace> faces;
  std::vector<Panel> panels;
  Sums triangles{};
  gp_Pnt reference;
  bool solid = false;
  bool normals = false;
  // Taken on the piece of the boundary being measured.
  mutable int points = 0;
};

} // namespace

void Shape::measures(double *out) const {
  Integrator integrator(shape);
  const Sums sum = integrator.total();
  out[0] = sum[0];
  out[1] = sum[1];
  const bool placed = integrator.has_solid() && sum[1] != 0.0;
  const gp_Pnt &origin = integrator.origin();
  out[2] = placed ? origin.X() + sum[2] / sum[1] : 0.0;
  out[3] = placed ? origin.Y() + sum[3] / sum[1] : 0.0;
  out[4] = placed ? origin.Z() + sum[4] / sum[1] : 0.0;
}

void measure_face(const TopoDS_Face &face, const gp_XYZ &origin, double &volume, gp_XYZ &normals) {
  const Sums sum = Integrator(face, origin).total();
  volume = sum[1];
  normals = gp_XYZ(sum[2], sum[3], sum[4]);
}

} // namespace occara::shape
