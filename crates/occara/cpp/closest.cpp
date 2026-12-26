#include "shape.hpp"
#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepTools.hxx>
#include <BRepTopAdaptor_FClass2d.hxx>
#include <BRep_Tool.hxx>
#include <BVH_BoxSet.hxx>
#include <BVH_Traverse.hxx>
#include <Poly_Triangulation.hxx>
#include <Precision.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <limits>
#include <memory>
#include <vector>

namespace occara::shape {

namespace {

// How far the triangles the search starts from leave the edges of a freeform face, in millimeters.
constexpr double DEFLECTION = 0.1;
// How many pairs of triangles the search follows at most.
constexpr size_t MAX_FOLLOWED = 100000;
// How many places of an edge are compared to find the one nearest to a point.
constexpr int EDGE_PLACES = 64;

// What a spot lies on: a face, or an edge of one as a surface whose second parameter does nothing.
struct Patch {
  std::shared_ptr<BRepAdaptor_Surface> surface;
  std::shared_ptr<BRepAdaptor_Curve> curve;
  double low[2] = {0, 0};
  double high[2] = {0, 0};

  gp_Pnt value(const double *x) const { return surface ? surface->Value(x[0], x[1]) : curve->Value(x[0]); }

  void d2(const double *x, gp_Pnt &at, gp_Vec *d, gp_Vec &uu, gp_Vec &vv, gp_Vec &uv) const {
    if (surface) {
      surface->D2(x[0], x[1], at, d[0], d[1], uu, vv, uv);
      return;
    }
    curve->D2(x[0], at, d[0], uu);
    d[1] = vv = uv = gp_Vec();
  }
};

struct EdgePlace {
  gp_XYZ at;
  double parameter;
  size_t edge;
};

struct FaceOf {
  Patch patch;
  std::unique_ptr<BRepTopAdaptor_FClass2d> inside;
  std::vector<Patch> edges;
  std::vector<EdgePlace> places;

  explicit FaceOf(const TopoDS_Face &face)
      : inside(std::make_unique<BRepTopAdaptor_FClass2d>(face, Precision::PConfusion())) {
    patch.surface = std::make_shared<BRepAdaptor_Surface>(face);
    BRepTools::UVBounds(face, patch.low[0], patch.high[0], patch.low[1], patch.high[1]);
    for (TopExp_Explorer it(face, TopAbs_EDGE); it.More(); it.Next()) {
      const TopoDS_Edge &edge = TopoDS::Edge(it.Current());
      if (BRep_Tool::Degenerated(edge)) {
        continue;
      }
      Patch along;
      along.curve = std::make_shared<BRepAdaptor_Curve>(edge);
      along.low[0] = along.curve->FirstParameter();
      along.high[0] = along.curve->LastParameter();
      for (int i = 0; i <= EDGE_PLACES; ++i) {
        const double parameter = along.low[0] + (along.high[0] - along.low[0]) * i / EDGE_PLACES;
        places.push_back({along.curve->Value(parameter).XYZ(), parameter, edges.size()});
      }
      edges.push_back(along);
    }
  }

  bool holds(const double *x) const { return inside->Perform(gp_Pnt2d(x[0], x[1])) != TopAbs_OUT; }

  const EdgePlace *nearest(const gp_XYZ &at) const {
    const EdgePlace *found = nullptr;
    for (const EdgePlace &place : places) {
      if (!found || (place.at - at).SquareModulus() < (found->at - at).SquareModulus()) {
        found = &place;
      }
    }
    return found;
  }
};

struct Triangle {
  gp_XYZ corners[3];
  gp_XY parameters[3];
  int face;
  // How far the face leaves it at most.
  double leaves;
};

// Weights of the corners of two triangles where they are closest.
struct Closest {
  double square = std::numeric_limits<double>::infinity();
  std::array<double, 3> on[2];

  void offer(double other, const std::array<double, 3> &a, const std::array<double, 3> &b) {
    if (other < square) {
      square = other;
      on[0] = a;
      on[1] = b;
    }
  }
};

double unit(double value) { return std::clamp(value, 0.0, 1.0); }

gp_XYZ at(const Triangle &triangle, const std::array<double, 3> &weights) {
  return triangle.corners[0] * weights[0] + triangle.corners[1] * weights[1] +
         triangle.corners[2] * weights[2];
}

// The closest points of side `i` of `a` and side `j` of `b`.
void sides(const Triangle &a, int i, const Triangle &b, int j, Closest &closest) {
  const gp_XYZ &p = a.corners[i];
  const gp_XYZ &q = b.corners[j];
  const gp_XYZ d1 = a.corners[(i + 1) % 3] - p;
  const gp_XYZ d2 = b.corners[(j + 1) % 3] - q;
  const gp_XYZ r = p - q;
  const double aa = d1.Dot(d1), ee = d2.Dot(d2), f = d2.Dot(r), c = d1.Dot(r), bb = d1.Dot(d2);
  if (aa <= gp::Resolution() || ee <= gp::Resolution()) {
    return;
  }
  const double denominator = aa * ee - bb * bb;
  double s = denominator > 1e-12 * aa * ee ? unit((bb * f - c * ee) / denominator) : 0.0;
  const double t = unit((bb * s + f) / ee);
  s = unit((bb * t - c) / aa);
  std::array<double, 3> on_a{}, on_b{};
  on_a[i] = 1 - s;
  on_a[(i + 1) % 3] = s;
  on_b[j] = 1 - t;
  on_b[(j + 1) % 3] = t;
  closest.offer((p + d1 * s - q - d2 * t).SquareModulus(), on_a, on_b);
}

// Weights of the corners of `triangle` where the line of `point` along its normal meets it, if within it.
bool above(const gp_XYZ &point, const Triangle &triangle, std::array<double, 3> &weights) {
  const gp_XYZ e1 = triangle.corners[1] - triangle.corners[0];
  const gp_XYZ e2 = triangle.corners[2] - triangle.corners[0];
  const gp_XYZ to = point - triangle.corners[0];
  const double d11 = e1.Dot(e1), d12 = e1.Dot(e2), d22 = e2.Dot(e2);
  const double determinant = d11 * d22 - d12 * d12;
  if (determinant <= 1e-14 * d11 * d22) {
    return false;
  }
  const double v = (d22 * to.Dot(e1) - d12 * to.Dot(e2)) / determinant;
  const double w = (d11 * to.Dot(e2) - d12 * to.Dot(e1)) / determinant;
  weights = {1 - v - w, v, w};
  return v >= 0 && w >= 0 && v + w <= 1;
}

// The corners of `a` against the inside of `b`, and the sides of `a` that pass through it.
void corners(const Triangle &a, const Triangle &b, bool swapped, Closest &closest) {
  const gp_XYZ normal = (b.corners[1] - b.corners[0]).Crossed(b.corners[2] - b.corners[0]);
  double height[3];
  std::array<double, 3> foot;
  const auto offer = [&](double square, const std::array<double, 3> &on_a) {
    swapped ? closest.offer(square, foot, on_a) : closest.offer(square, on_a, foot);
  };
  for (int i = 0; i < 3; ++i) {
    height[i] = normal.Dot(a.corners[i] - b.corners[0]);
    if (above(a.corners[i], b, foot)) {
      std::array<double, 3> on_a{};
      on_a[i] = 1;
      offer((a.corners[i] - at(b, foot)).SquareModulus(), on_a);
    }
  }
  for (int i = 0; i < 3; ++i) {
    const int next = (i + 1) % 3;
    if (height[i] * height[next] < 0) {
      std::array<double, 3> on_a{};
      on_a[next] = height[i] / (height[i] - height[next]);
      on_a[i] = 1 - on_a[next];
      if (above(at(a, on_a), b, foot)) {
        offer(0, on_a);
      }
    }
  }
}

Closest between(const Triangle &a, const Triangle &b) {
  Closest closest;
  for (int i = 0; i < 3; ++i) {
    for (int j = 0; j < 3; ++j) {
      sides(a, i, b, j, closest);
    }
  }
  corners(a, b, false, closest);
  corners(b, a, true, closest);
  return closest;
}

// How far `point` is from `triangle`.
double off(const gp_XYZ &point, const Triangle &triangle) {
  std::array<double, 3> foot;
  if (above(point, triangle, foot)) {
    return (point - at(triangle, foot)).Modulus();
  }
  double square = std::numeric_limits<double>::infinity();
  for (int i = 0; i < 3; ++i) {
    const gp_XYZ along = triangle.corners[(i + 1) % 3] - triangle.corners[i], to = point - triangle.corners[i];
    const double t = unit(to.Dot(along) / std::max(along.SquareModulus(), gp::Resolution()));
    square = std::min(square, (to - along * t).SquareModulus());
  }
  return std::sqrt(square);
}

// How far `face` leaves a triangle between its corners. A quadratic surface leaves it by at most
// four thirds of what it does at the middle of a side.
double leaves(const FaceOf &face, const Triangle &triangle) {
  if (face.patch.surface->GetType() == GeomAbs_Plane) {
    return 0;
  }
  const auto apart = [&](const gp_XYZ &weights) {
    double x[2] = {0, 0};
    for (int k = 0; k < 3; ++k) {
      x[0] += triangle.parameters[k].X() * weights.Coord(k + 1);
      x[1] += triangle.parameters[k].Y() * weights.Coord(k + 1);
    }
    return off(face.patch.value(x).XYZ(), triangle);
  };
  const double third = 1.0 / 3;
  return 4.0 / 3 *
         std::max({apart({0.5, 0.5, 0}), apart({0, 0.5, 0.5}), apart({0.5, 0, 0.5}), apart({third, third, third})});
}

using Boxes = BVH_BoxSet<double, 3, int>;

struct Triangles {
  std::vector<FaceOf> faces;
  std::vector<Triangle> all;
  Boxes boxes;
  // The most any face leaves its triangles.
  double most = 0;

  explicit Triangles(const TopoDS_Shape &shape) {
    IMeshTools_Parameters parameters;
    parameters.Deflection = DEFLECTION;
    parameters.Angle = 0.5;
    // Refining the inside of a face takes most of the time, and `leaves` knows how far it is off.
    parameters.ControlSurfaceDeflection = false;
    BRepMesh_IncrementalMesh mesher(shape, parameters);
    for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
      const TopoDS_Face &face = TopoDS::Face(it.Current());
      TopLoc_Location location;
      const Handle(Poly_Triangulation) &mesh = BRep_Tool::Triangulation(face, location);
      if (mesh.IsNull() || !mesh->HasUVNodes()) {
        continue;
      }
      faces.emplace_back(face);
      for (int i = 1; i <= mesh->NbTriangles(); ++i) {
        int nodes[3];
        mesh->Triangle(i).Get(nodes[0], nodes[1], nodes[2]);
        Triangle triangle;
        triangle.face = static_cast<int>(faces.size()) - 1;
        BVH_Box<double, 3> box;
        for (int k = 0; k < 3; ++k) {
          const gp_Pnt at = mesh->Node(nodes[k]).Transformed(location.Transformation());
          triangle.corners[k] = at.XYZ();
          triangle.parameters[k] = mesh->UVNode(nodes[k]).XY();
          box.Add(BVH_Vec3d(at.X(), at.Y(), at.Z()));
        }
        triangle.leaves = leaves(faces.back(), triangle);
        most = std::max(most, triangle.leaves);
        boxes.Add(static_cast<int>(all.size()), box);
        all.push_back(triangle);
      }
    }
    boxes.Build();
  }
};

// Solves the symmetric `m` x = `r` in place, false when `m` is not positive definite.
bool solve(double (&m)[4][4], double (&r)[4]) {
  for (int i = 0; i < 4; ++i) {
    for (int j = 0; j <= i; ++j) {
      double sum = m[i][j];
      for (int k = 0; k < j; ++k) {
        sum -= m[i][k] * m[j][k];
      }
      if (i == j && !(sum > 0)) {
        return false;
      }
      m[i][j] = i == j ? std::sqrt(sum) : sum / m[j][j];
    }
  }
  for (int i = 0; i < 4; ++i) {
    for (int k = 0; k < i; ++k) {
      r[i] -= m[i][k] * r[k];
    }
    r[i] /= m[i][i];
  }
  for (int i = 3; i >= 0; --i) {
    for (int k = i + 1; k < 4; ++k) {
      r[i] -= m[k][i] * r[k];
    }
    r[i] /= m[i][i];
  }
  return true;
}

// Moves the parameters `x` on both patches to where they are closest nearby.
void descend(const Patch &a, const Patch &b, double (&x)[4]) {
  const Patch *const of[2] = {&a, &b};
  const auto square = [&](const double(&at)[4]) {
    return a.value(at).SquareDistance(b.value(at + 2));
  };
  double damping = 1e-6;
  double current = square(x);
  for (int turn = 0; turn < 60; ++turn) {
    gp_Pnt p, q;
    gp_Vec d[4], uu[2], vv[2], uv[2];
    a.d2(x, p, d, uu[0], vv[0], uv[0]);
    b.d2(x + 2, q, d + 2, uu[1], vv[1], uv[1]);
    const gp_Vec apart(q, p);
    d[2].Reverse();
    d[3].Reverse();
    double hessian[4][4], gradient[4];
    for (int i = 0; i < 4; ++i) {
      gradient[i] = -apart.Dot(d[i]);
      for (int j = 0; j < 4; ++j) {
        hessian[i][j] = d[i].Dot(d[j]);
      }
    }
    for (int side = 0; side < 2; ++side) {
      const double sign = side == 0 ? 1 : -1;
      const int u = 2 * side, v = u + 1;
      hessian[u][u] += sign * apart.Dot(uu[side]);
      hessian[v][v] += sign * apart.Dot(vv[side]);
      hessian[u][v] += sign * apart.Dot(uv[side]);
      hessian[v][u] += sign * apart.Dot(uv[side]);
    }
    // A parameter at its end stays there while the way on leads past it.
    for (int i = 0; i < 4; ++i) {
      const Patch &patch = *of[i / 2];
      if ((x[i] <= patch.low[i % 2] && gradient[i] <= 0) || (x[i] >= patch.high[i % 2] && gradient[i] >= 0)) {
        for (int j = 0; j < 4; ++j) {
          hessian[i][j] = hessian[j][i] = 0;
        }
        hessian[i][i] = 1;
        gradient[i] = 0;
      }
    }
    bool moved = false;
    double gained = 0;
    for (; damping < 1e8; damping *= 8) {
      double m[4][4], step[4];
      for (int i = 0; i < 4; ++i) {
        for (int j = 0; j < 4; ++j) {
          m[i][j] = hessian[i][j];
        }
        m[i][i] += damping * std::max(d[i].SquareMagnitude(), Precision::SquareConfusion());
        step[i] = gradient[i];
      }
      if (!solve(m, step)) {
        continue;
      }
      double next[4];
      for (int i = 0; i < 4; ++i) {
        const Patch &patch = *of[i / 2];
        next[i] = std::clamp(x[i] + step[i], patch.low[i % 2], patch.high[i % 2]);
      }
      const double there = square(next);
      if (there < current) {
        gained = std::sqrt(current) - std::sqrt(there);
        current = there;
        std::copy(std::begin(next), std::end(next), std::begin(x));
        damping = std::max(damping / 16, 1e-12);
        moved = true;
        break;
      }
    }
    if (!moved || gained < 1e-9) {
      return;
    }
  }
}

// The closest places of two triangles.
struct Pair {
  // No spot of their faces is closer than this.
  double least = std::numeric_limits<double>::infinity();
  int a = 0, b = 0;
  std::array<double, 3> on[2];
};

struct Spot {
  double distance = std::numeric_limits<double>::infinity();
  gp_Pnt on[2];
};

// The closest spot near a pair of triangles, on the faces or on the edges they end at.
Spot follow(const Triangles &a, const Triangles &b, const Pair &pair) {
  const Triangle *const triangles[2] = {&a.all[pair.a], &b.all[pair.b]};
  const FaceOf *const faces[2] = {&a.faces[triangles[0]->face], &b.faces[triangles[1]->face]};
  const Patch *patches[2] = {&faces[0]->patch, &faces[1]->patch};
  double x[4] = {0, 0, 0, 0};
  for (int side = 0; side < 2; ++side) {
    for (int k = 0; k < 3; ++k) {
      x[2 * side] += triangles[side]->parameters[k].X() * pair.on[side][k];
      x[2 * side + 1] += triangles[side]->parameters[k].Y() * pair.on[side][k];
    }
  }
  // Both sides can end at an edge, each once.
  for (int turn = 0; turn < 3; ++turn) {
    descend(*patches[0], *patches[1], x);
    bool past = false;
    for (int side = 0; side < 2; ++side) {
      if (!patches[side]->surface || faces[side]->holds(x + 2 * side)) {
        continue;
      }
      const EdgePlace *const place = faces[side]->nearest(at(*triangles[side], pair.on[side]));
      if (!place) {
        return Spot{};
      }
      patches[side] = &faces[side]->edges[place->edge];
      x[2 * side] = place->parameter;
      x[2 * side + 1] = 0;
      past = true;
    }
    if (!past) {
      break;
    }
  }
  const gp_Pnt p = patches[0]->value(x), q = patches[1]->value(x + 2);
  return Spot{p.Distance(q), {p, q}};
}

// Finds for each triangle the one of the other shape that can hold the closest spot with it.
class Near : public BVH_PairTraverse<double, 3, Boxes> {
public:
  Near(Triangles &a, Triangles &b, double closest)
      : a(a), b(b), closest(closest), of_a(a.all.size()), of_b(b.all.size()) {
    SetBVHSets(&a.boxes, &b.boxes);
  }

  bool RejectNode(const BVH_Vec3d &min1, const BVH_Vec3d &max1, const BVH_Vec3d &min2,
                  const BVH_Vec3d &max2, double &metric) const override {
    metric = 0;
    for (int axis = 0; axis < 3; ++axis) {
      const double apart = std::max({0.0, min1[axis] - max2[axis], min2[axis] - max1[axis]});
      metric += apart * apart;
    }
    const double reach = closest + a.most + b.most;
    return metric > reach * reach;
  }

  bool IsMetricBetter(const double &one, const double &other) const override { return one < other; }

  bool Accept(const int i, const int j) override {
    Pair pair;
    pair.a = a.boxes.Element(i);
    pair.b = b.boxes.Element(j);
    const Triangle &first = a.all[pair.a], &second = b.all[pair.b];
    const Closest found = between(first, second);
    const double distance = std::sqrt(found.square), leave = first.leaves + second.leaves;
    pair.least = std::max(distance - leave, 0.0);
    if (pair.least >= closest) {
      return false;
    }
    pair.on[0] = found.on[0];
    pair.on[1] = found.on[1];
    for (Pair *kept : {&of_a[pair.a], &of_b[pair.b]}) {
      if (pair.least < kept->least) {
        *kept = pair;
      }
    }
    // Twice, since a triangle can reach past the edge of its face.
    closest = std::min(closest, distance + 2 * leave);
    return true;
  }

  // Those that can lead to a spot closer than `distance`, the most promising first.
  std::vector<Pair> closer(double distance) const {
    std::vector<Pair> all;
    for (const std::vector<Pair> *of : {&of_a, &of_b}) {
      for (const Pair &pair : *of) {
        // The other half holds a pair that is the best of both its triangles too.
        if (pair.least < distance && !(of == &of_b && of_a[pair.a].b == pair.b)) {
          all.push_back(pair);
        }
      }
    }
    std::stable_sort(all.begin(), all.end(),
                     [](const Pair &one, const Pair &other) { return one.least < other.least; });
    return all;
  }

private:
  Triangles &a;
  Triangles &b;
  // No farther apart than this.
  double closest;
  std::vector<Pair> of_a;
  std::vector<Pair> of_b;
};

bool freeform(const TopoDS_Shape &shape) {
  for (TopExp_Explorer it(shape, TopAbs_FACE); it.More(); it.Next()) {
    switch (BRepAdaptor_Surface(TopoDS::Face(it.Current()), false).GetType()) {
    case GeomAbs_Plane:
    case GeomAbs_Cylinder:
    case GeomAbs_Cone:
    case GeomAbs_Sphere:
      break;
    default:
      return true;
    }
  }
  return false;
}

} // namespace

bool Shape::has_freeform_face() const { return freeform(shape); }

bool Shape::closest(const Shape &other, double *out) const {
  if (!distance(other, out)) {
    return false;
  }
  double &found = out[0], &least = out[7];
  least = found;
  if (found <= Precision::Confusion() || (!freeform(shape) && !freeform(other.shape))) {
    return true;
  }
  Triangles a(shape), b(other.shape);
  if (a.all.empty() || b.all.empty()) {
    return true;
  }
  Near search(a, b, found);
  search.Select();
  size_t followed = 0;
  for (const Pair &pair : search.closer(found)) {
    if (pair.least >= found) {
      break;
    }
    if (found <= Precision::Confusion()) {
      break;
    }
    if (followed++ == MAX_FOLLOWED) {
      least = pair.least;
      return true;
    }
    const Spot spot = follow(a, b, pair);
    if (spot.distance < found) {
      found = spot.distance;
      spot.on[0].Coord(out[1], out[2], out[3]);
      spot.on[1].Coord(out[4], out[5], out[6]);
    }
  }
  least = found;
  return true;
}

} // namespace occara::shape
