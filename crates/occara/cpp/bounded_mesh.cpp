#include "bounded_mesh.hpp"
#include <BRepAdaptor_Surface.hxx>
#include <BRepMesh_Context.hxx>
#include <BRepMesh_DefaultRangeSplitter.hxx>
#include <BRepMesh_Deflection.hxx>
#include <BRepMesh_DelaunayBaseMeshAlgo.hxx>
#include <BRepMesh_EdgeDiscret.hxx>
#include <BRepMesh_FaceDiscret.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepMesh_MeshAlgoFactory.hxx>
#include <BRep_Tool.hxx>
#include <GCPnts_TangentialDeflection.hxx>
#include <IMeshData_Edge.hxx>
#include <IMeshData_Face.hxx>
#include <IMeshData_Model.hxx>
#include <IMeshData_PCurve.hxx>
#include <IMeshData_Wire.hxx>
#include <OSD_Parallel.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <algorithm>
#include <array>
#include <cmath>
#include <functional>
#include <numeric>
#include <unordered_set>
#include <vector>
#ifdef __GNUC__
// The kernel's header counts in a variable it never reads.
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-but-set-variable"
#endif
#include <BRepMesh_DelaunayDeflectionControlMeshAlgo.hxx>
#ifdef __GNUC__
#pragma GCC diagnostic pop
#endif

namespace {
// The curved faces of a shape share so many triangles, about twice what the largest saved example takes.
// Meshing one face of them takes up to a gigabyte for a few seconds.
constexpr double MOST_TRIANGLES = 300'000;
// A full circle takes as many at a deflection of 0.01 mm when its radius is 6.3 m. A flat face takes time
// with the square of the points around it.
constexpr double MOST_EDGE_POINTS = 5'000;

// A file keeps the triangles of the kernel until all curved faces together take more, or one of them takes
// more than the second number. Meshing one takes memory with the square of its triangles, about 1.2 GB for so
// many, and over 6 GB for a million.
constexpr double UNEVEN_EXACT = 1'000'000;
constexpr double MOST_IN_KERNEL = 300'000;
// The kernel looks up triangles of a flat face in a few hundred cells. Of a face with so many points around it
// each takes gigabytes, so it gets fewer cells.
constexpr double MANY_AROUND = 5'000;
// Even so its memory grows with the square of the points of each outline, about 3 GB for so many squares.
constexpr double MOST_SQUARED_EXACT = 2e9;
// The kernel lays a grid on a cone, which needs none. One with so many triangles takes over half a gigabyte.
constexpr double LARGE_CONE = 100'000;
// Where the outline covers less of the box around it, the number of triangles inside is a guess.
constexpr double SMALL_PART = 0.1;

using Range = std::array<double, 2>;

template <typename F>
void each_boundary_curve(const IMeshData::IFaceHandle &face, F take) {
  for (int i = 0; i < face->WiresNb(); ++i) {
    const IMeshData::IWireHandle &wire = face->GetWire(i);
    for (int j = 0; j < wire->EdgesNb(); ++j) {
      take(wire->GetEdge(j)->GetPCurve(face.get(), wire->GetEdgeOrientation(j)));
    }
  }
}

// Where from `from` to `to` along v the circles of a surface of revolution bend most, else the middle.
double tightest_circle(const BRepAdaptor_Surface &surface, double from, double to) {
  const double middle = (from + to) / 2.0;
  switch (surface.GetType()) {
  case GeomAbs_Sphere:
    return std::clamp(0.0, from, to);
  case GeomAbs_Torus:
    return std::clamp(M_PI * std::round(middle / M_PI), from, to);
  case GeomAbs_Cone: {
    const gp_Cone cone = surface.Cone();
    const auto radius_at = [&](double v) { return std::abs(cone.RefRadius() + v * std::sin(cone.SemiAngle())); };
    return radius_at(from) > radius_at(to) ? from : to;
  }
  default:
    return middle;
  }
}

// How tightly a face curves along its two parameters, looked at over the box around it.
class Bends {
  struct Look {
    // The squared rows per unit of each parameter at a deflection of 1, and the rows per unit the angle asks for.
    Range bend{}, turn{};
  };
  std::array<int, 2> count;
  std::vector<Look> looks;
  Range low, cell{};
  // The face's area times how tightly it curves the way it curves most.
  double weight = 0.0;

  // At least twice in each piece of a spline, unless it has very many.
  static int looks_along(int pieces) { return std::clamp(2 * pieces, 12, 96); }

  // The rows each cell of the looks takes along parameter `k`.
  std::vector<double> rows(int k, double deflection) const {
    std::vector<double> result(count[k]);
    for (int i = 0; i < count[0]; ++i) {
      for (int j = 0; j < count[1]; ++j) {
        const Look &look = looks[i * count[1] + j];
        double &most = result[k == 0 ? i : j];
        most = std::max({most, cell[k] * std::sqrt(look.bend[k] / deflection), cell[k] * look.turn[k]});
      }
    }
    return result;
  }

  static double steps(const std::vector<double> &rows) {
    return std::max(std::accumulate(rows.begin(), rows.end(), 0.0), 1.0);
  }

public:
  Bends(const BRepAdaptor_Surface &surface, Range from, Range to, double angle)
      : count{looks_along(surface.NbUIntervals(GeomAbs_CN)), looks_along(surface.NbVIntervals(GeomAbs_CN))},
        looks(static_cast<size_t>(count[0]) * count[1]), low(from) {
    for (int k = 0; k < 2; ++k) {
      cell[k] = (to[k] - from[k]) / count[k];
    }
    for (int i = 0; i < count[0]; ++i) {
      for (int j = 0; j < count[1]; ++j) {
        gp_Pnt point;
        gp_Vec du, dv, duu, dvv, duv;
        const double from_v = low[1] + j * cell[1];
        const double at_v = tightest_circle(surface, from_v, from_v + cell[1]);
        surface.D2(low[0] + (i + 0.5) * cell[0], at_v, point, du, dv, duu, dvv, duv);
        const gp_Vec across = du.Crossed(dv);
        const double area = across.Magnitude(), u = du.Magnitude(), v = dv.Magnitude();
        if (!(area > 1e-12 * u * v)) {
          // A tip has no normal.
          continue;
        }
        const double uu = duu.Dot(across) / area, uv = duv.Dot(across) / area, vv = dvv.Dot(across) / area;
        const double mean = (uu * v * v - 2.0 * uv * du.Dot(dv) + vv * u * u) / (2.0 * area * area);
        const double gauss = (uu * vv - uv * uv) / (area * area);
        const double tightest = std::abs(mean) + std::sqrt(std::max(mean * mean - gauss, 0.0));
        weight += tightest * area * cell[0] * cell[1];
        // Two triangles over a step of du and dv stray by at most (|uu| du^2 + 2 |uv| du dv + |vv| dv^2) / 8.
        // Each way takes half of that, the middle term split so that both take the same of it.
        Look &look = looks[i * count[1] + j];
        look.bend = {(std::abs(uu) + std::abs(uv) * u / v) / 4.0, (std::abs(vv) + std::abs(uv) * v / u) / 4.0};
        look.turn = {std::abs(uu) / u / angle, std::abs(vv) / v / angle};
      }
    }
  }

  // About how many triangles of equal sides the face takes.
  double even_triangles(double deflection) const { return weight * 5.0 / (8.0 * deflection); }

  // About how many triangles the rows make.
  double row_triangles(double deflection) const {
    return 2.0 * steps(rows(0, deflection)) * steps(rows(1, deflection));
  }

  // The deflection from `finest` on at which the rows make about `most` triangles or fewer.
  double coarsened(double finest, double most) const {
    double deflection = finest;
    // The angle asks for some rows at any deflection.
    for (int i = 0; i < 20; ++i) {
      const double over = row_triangles(deflection) / most;
      if (over <= 1.0) {
        break;
      }
      deflection *= std::max(over, 1.1);
    }
    return deflection;
  }

  // Where the rows lie along parameter `k`, without the two ends.
  std::vector<double> places(int k, double deflection) const {
    const std::vector<double> own = rows(k, deflection);
    const double all = std::accumulate(own.begin(), own.end(), 0.0);
    const int wanted = static_cast<int>(std::ceil(steps(own)));
    std::vector<double> result;
    int at = 0;
    double before = 0.0;
    for (int i = 1; i < wanted; ++i) {
      const double here = all * i / wanted;
      while (at + 1 < count[k] && before + own[at] < here) {
        before += own[at++];
      }
      const double part = own[at] > 0.0 ? std::min((here - before) / own[at], 1.0) : 0.5;
      result.push_back(low[k] + (at + part) * cell[k]);
    }
    return result;
  }
};

// The parameters a face lies in.
struct Outline {
  Range from{RealLast(), RealLast()}, to{RealFirst(), RealFirst()};
  // Which part of the box from `from` to `to` lies inside the outline.
  double part = 1.0;

  explicit Outline(const IMeshData::IFaceHandle &face) {
    double twice = 0.0;
    each_boundary_curve(face, [&](const IMeshData::IPCurveHandle &curve) {
      const double way = curve->IsForward() ? 1.0 : -1.0;
      for (int i = 0; i < curve->ParametersNb(); ++i) {
        const gp_Pnt2d &at = curve->GetPoint(i);
        from = {std::min(from[0], at.X()), std::min(from[1], at.Y())};
        to = {std::max(to[0], at.X()), std::max(to[1], at.Y())};
        twice += i == 0 ? 0.0 : way * curve->GetPoint(i - 1).XY().Crossed(at.XY());
      }
    });
    const double box = (to[0] - from[0]) * (to[1] - from[1]);
    if (box > 0.0) {
      part = std::min(std::abs(twice) / 2.0 / box, 1.0);
    }
  }
};

Bends bends_of(const IMeshData::IFaceHandle &face, double angle) {
  const Outline outline(face);
  return Bends(*face->GetSurface(), outline.from, outline.to, angle);
}

// About how many triangles the kernel makes of a cone, on which it lays a grid (`BRepMesh_ConeRangeSplitter`).
double cone_triangles(const IMeshData::IFaceHandle &face, const IMeshTools_Parameters &parameters) {
  const Outline outline(face);
  const gp_Cone cone = face->GetSurface()->Cone();
  const auto radius_at = [&](double v) { return std::abs(cone.RefRadius() + v * std::sin(cone.SemiAngle())); };
  const double radius = std::max(radius_at(outline.from[1]), radius_at(outline.to[1]));
  const double step = GCPnts_TangentialDeflection::ArcAngularStep(radius, parameters.Deflection, parameters.Angle, parameters.MinSize);
  const double along = (outline.to[1] - outline.from[1]) / (step * radius);
  return 2.0 * (outline.to[0] - outline.from[0]) / step * along / std::max(std::log(along), 1.0);
}

// Whether the kernel knows how far apart rows on a face of the type may lie.
bool knows_rows(GeomAbs_SurfaceType type) {
  return type == GeomAbs_Torus || type == GeomAbs_Sphere || type == GeomAbs_Cone;
}

// About how many triangles the kernel makes of another face that takes points inside.
double kernel_triangles(const IMeshData::IFaceHandle &face, const IMeshTools_Parameters &parameters) {
  const Bends bends = bends_of(face, parameters.Angle);
  return knows_rows(face->GetSurface()->GetType()) ? bends.row_triangles(parameters.Deflection) : bends.even_triangles(parameters.Deflection);
}

// The rows of a face and its parameters in steps between them, so that triangles between rows have even sides.
class RowSplitter : public BRepMesh_DefaultRangeSplitter {
  double angle = 0.0;

public:
  std::array<std::vector<double>, 2> rows;

  void Reset(const IMeshData::IFaceHandle &face, const IMeshTools_Parameters &parameters) override {
    BRepMesh_DefaultRangeSplitter::Reset(face, parameters);
    angle = parameters.Angle;
  }

protected:
  void computeDelta(const double, const double) override {
    const auto &[from_u, to_u] = GetRangeU();
    const auto &[from_v, to_v] = GetRangeV();
    const Bends bends(*GetSurface(), {from_u, from_v}, {to_u, to_v}, angle);
    const double deflection = GetDFace()->GetDeflection();
    rows = {bends.places(0, deflection), bends.places(1, deflection)};
    myDelta = {(to_u - from_u) / (rows[0].size() + 1.0), (to_v - from_v) / (rows[1].size() + 1.0)};
  }
};

// Meshes a face with the points where its rows cross.
class RowAlgo : public BRepMesh_DelaunayDeflectionControlMeshAlgo<RowSplitter, BRepMesh_DelaunayBaseMeshAlgo> {
  static constexpr int ROUNDS = 9;
  const bool exact;

  // Where the boundary crosses each row in u, in order along v. The face lies between every other two.
  std::vector<std::vector<double>> crossings(const std::vector<double> &rows) const {
    std::vector<std::vector<double>> result(rows.size());
    each_boundary_curve(getDFace(), [&](const IMeshData::IPCurveHandle &curve) {
      for (int i = 1; i < curve->ParametersNb(); ++i) {
        gp_Pnt2d from = curve->GetPoint(i - 1), to = curve->GetPoint(i);
        if (from.X() > to.X()) {
          std::swap(from, to);
        }
        for (auto row = std::lower_bound(rows.begin(), rows.end(), from.X()); row != rows.end() && *row < to.X();
             ++row) {
          const double part = (*row - from.X()) / (to.X() - from.X());
          result[row - rows.begin()].push_back(from.Y() + part * (to.Y() - from.Y()));
        }
      }
    });
    for (std::vector<double> &crossed : result) {
      std::sort(crossed.begin(), crossed.end());
    }
    return result;
  }

  // Splits the triangles furthest from the surface until all lie within about the face's deflection or there
  // are a quarter more. A straight edge has no points in between, so beside a twisted face the rows alone
  // leave some a hundred times as far.
  void split_far(BRepMesh_Delaun &mesher, Message_ProgressScope &steps) {
    const auto triangles = [&] { return getStructure()->ElementsOfDomain().Extent(); };
    const double deflection = getDFace()->GetDeflection(), most = 1.25 * triangles();
    for (double over = 24.0; over > 1.5 && triangles() > 0 && triangles() <= most;) {
      over = std::max(over / 2.0, 1.5);
      getDFace()->SetDeflection(over * deflection);
      // Afterwards the face holds how far the furthest lies.
      optimizeMesh(mesher, steps.Next());
      over = std::min(over, getDFace()->GetDeflection() / deflection);
    }
  }

public:
  explicit RowAlgo(bool exact) : exact(exact) {}

protected:
  // The kernel looks up the circles around triangles in cells. Small ones take gigabytes, since the first
  // triangles reach across the face and lie in all of them.
  std::pair<int, int> getCellsCount(const int) override {
    constexpr size_t STEPS = 32;
    const auto &[u, v] = getRangeSplitter().rows;
    if (exact) {
      return {1, 1};
    }
    return {static_cast<int>(std::max<size_t>(u.size() / STEPS, 2)), static_cast<int>(std::max<size_t>(v.size() / STEPS, 2))};
  }

  // Inserts every 256th row first, then those between them and so on. The kernel's own order leaves triangles
  // that reach across the face until the last point, and their circles take memory in every cell.
  void insert_in_rounds(BRepMesh_Delaun &mesher, std::array<IMeshData::VectorOfInteger, ROUNDS> &points,
                        const Message_ProgressRange &range) {
    const auto cells = [](const std::vector<double> &rows, int round) {
      return std::min(static_cast<int>(rows.size() >> round) / 8, 32);
    };
    const auto &[u, v] = getRangeSplitter().rows;
    Message_ProgressScope steps(range, "Rounds", ROUNDS);
    for (int round = ROUNDS - 1; round >= 0; --round) {
      if (!points[round].IsEmpty()) {
        mesher.InitCirclesTool(cells(u, round), cells(v, round));
        mesher.AddVertices(points[round], steps.Next());
      }
    }
  }

  // The kernel holds every point against the whole boundary, which takes most of the time of a long face.
  void postProcessMesh(BRepMesh_Delaun &mesher, const Message_ProgressRange &range) override {
    const auto &[u, v] = getRangeSplitter().rows;
    const std::vector<std::vector<double>> crossed = crossings(u);
    // Closer to the boundary a point only makes thin triangles.
    const double gap = 0.2 * getRangeSplitter().GetDelta().second;
    std::array<IMeshData::VectorOfInteger, ROUNDS> points;
    for (size_t i = 0; i < u.size(); ++i) {
      for (size_t k = 1; k < crossed[i].size(); k += 2) {
        const auto first = std::upper_bound(v.begin(), v.end(), crossed[i][k - 1] + gap);
        for (auto at = first; at != v.end() && *at < crossed[i][k] - gap; ++at) {
          const gp_Pnt2d point(u[i], *at);
          const size_t place = (i + 1) | (at - v.begin() + 1);
          int round = 0;
          while (exact && round + 1 < ROUNDS && (place >> round & 1) == 0) {
            ++round;
          }
          points[round].Append(registerNode(getRangeSplitter().Point(point), point, BRepMesh_Free, false));
        }
      }
    }
    Message_ProgressScope steps(range, "Rows", 5);
    if (!exact) {
      mesher.AddVertices(points[0], steps.Next());
      split_far(mesher, steps);
      return;
    }
    insert_in_rounds(mesher, points, steps.Next());
    // Like the kernel this leaves those faces whose rows are exact. Around the pole of a ball it would split
    // triangles without end.
    if (!knows_rows(getDFace()->GetSurface()->GetType()) && getStructure()->ElementsOfDomain().Extent() > 0) {
      optimizeMesh(mesher, steps.Next());
    }
  }
};

// Meshes a flat face like the kernel with the fewest cells.
class FlatAlgo : public BRepMesh_DelaunayNodeInsertionMeshAlgo<BRepMesh_DefaultRangeSplitter, BRepMesh_DelaunayBaseMeshAlgo> {
protected:
  std::pair<int, int> getCellsCount(const int) override { return {1, 1}; }
};

using Faces = std::unordered_set<const IMeshData_Face *>;

// Meshes the faces `in_rows` by rows, those `in_few_cells` with fewer cells and the others as the kernel does.
class ChosenAlgo : public IMeshTools_MeshAlgo {
  const Faces &in_rows, &in_few_cells;
  const bool exact;
  occ::handle<IMeshTools_MeshAlgo> kernel;

public:
  ChosenAlgo(const Faces &in_rows, const Faces &in_few_cells, bool exact,
             const occ::handle<IMeshTools_MeshAlgo> &kernel)
      : in_rows(in_rows), in_few_cells(in_few_cells), exact(exact), kernel(kernel) {}

  void Perform(const IMeshData::IFaceHandle &face, const IMeshTools_Parameters &parameters,
               const Message_ProgressRange &range) override {
    if (in_rows.count(face.get()) != 0) {
      RowAlgo(exact).Perform(face, parameters, range);
    } else if (in_few_cells.count(face.get()) != 0) {
      FlatAlgo().Perform(face, parameters, range);
    } else {
      kernel->Perform(face, parameters, range);
    }
  }
};

class ChosenAlgoFactory : public BRepMesh_MeshAlgoFactory {
public:
  Faces in_rows, in_few_cells;
  // Whether the rows stay within the deflection whatever that takes.
  bool exact = false;

  occ::handle<IMeshTools_MeshAlgo> GetAlgo(const GeomAbs_SurfaceType type,
                                           const IMeshTools_Parameters &parameters) const override {
    return new ChosenAlgo(in_rows, in_few_cells, exact, BRepMesh_MeshAlgoFactory::GetAlgo(type, parameters));
  }
};

// The most each of `amounts` may take so that all together take at most `most`, without a limit when they do.
double fair_share(std::vector<double> amounts, double most) {
  std::sort(amounts.begin(), amounts.end());
  for (size_t i = 0; i < amounts.size(); ++i) {
    const double share = most / static_cast<double>(amounts.size() - i);
    if (amounts[i] > share) {
      return share;
    }
    most -= amounts[i];
  }
  return RealLast();
}

// The sum of the largest of `amounts` that a computer with many cores works on at the same time. A fixed
// number, so that every computer takes the same shapes.
double largest(std::vector<double> amounts) {
  std::sort(amounts.begin(), amounts.end(), std::greater<>());
  amounts.resize(std::min<size_t>(amounts.size(), 16));
  return std::accumulate(amounts.begin(), amounts.end(), 0.0);
}

struct Limits {
  // From how many triangles of all curved faces together the greediest get rows.
  double uneven_from;
  // From how many of the rows they get a larger deflection.
  double coarser_from;
  // Above how many for the whole shape it gets none.
  double most;
  // The most points of an outline squared, summed over the flat faces meshed at the same time, above which no
  // number of triangles tells what it takes.
  double squared;
};

class BoundedFaces : public BRepMesh_FaceDiscret {
  const Limits limits;
  occ::handle<ChosenAlgoFactory> algos;

  BoundedFaces(const Limits &limits, const occ::handle<ChosenAlgoFactory> &algos)
      : BRepMesh_FaceDiscret(algos), limits(limits), algos(algos) {}

public:
  PlannedMesh planned;

  explicit BoundedFaces(const Limits &limits) : BoundedFaces(limits, new ChosenAlgoFactory) {
    algos->exact = limits.coarser_from == RealLast();
  }

protected:
  bool performInternal(const occ::handle<IMeshData_Model> &model, const IMeshTools_Parameters &parameters,
                       const Message_ProgressRange &range) override {
    // The triangles the kernel makes of each face that takes points inside, and those of its cones, which it
    // meshes in the same way until one takes a lot of memory.
    std::vector<double> kernel(model->FacesNb()), cones(kernel.size());
    std::vector<double> parts(kernel.size(), 1.0);
    OSD_Parallel::For(
        0, model->FacesNb(),
        [&](int i) {
          const IMeshData::IFaceHandle &face = model->GetFace(i);
          const GeomAbs_SurfaceType type = face->GetSurface()->GetType();
          if (face->IsSet(IMeshData_Failure) || type == GeomAbs_Plane || type == GeomAbs_Cylinder) {
            return;
          }
          try {
            if (type != GeomAbs_Cone) {
              kernel[i] = kernel_triangles(face, parameters);
            } else if (algos->exact) {
              cones[i] = cone_triangles(face, parameters);
            }
            parts[i] = Outline(face).part;
          } catch (const Standard_Failure &) {
            // A surface without curvature somewhere stays with the kernel.
          }
        },
        !parameters.InParallel);
    const double kernel_share = std::min(fair_share(kernel, limits.uneven_from), MOST_IN_KERNEL);
    std::vector<double> rows(kernel.size());
    for (size_t i = 0; i < kernel.size(); ++i) {
      if (kernel[i] > kernel_share || cones[i] > LARGE_CONE) {
        const IMeshData::IFaceHandle &face = model->GetFace(static_cast<int>(i));
        algos->in_rows.insert(face.get());
        rows[i] = bends_of(face, parameters.Angle).row_triangles(parameters.Deflection);
      }
    }
    std::vector<double> inside(kernel.size()), squares(kernel.size());
    double guessed = 0.0;
    for (size_t i = 0; i < kernel.size(); ++i) {
      const IMeshData::IFaceHandle &face = model->GetFace(static_cast<int>(i));
      const bool flat = face->GetSurface()->GetType() == GeomAbs_Plane;
      inside[i] = parts[i] * (rows[i] > 0.0 ? rows[i] : kernel[i] + cones[i]);
      guessed += parts[i] < SMALL_PART ? inside[i] : 0.0;
      double around = 0.0;
      for (int j = 0; j < face->WiresNb(); ++j) {
        double points = 0.0;
        for (int k = 0; k < face->GetWire(j)->EdgesNb(); ++k) {
          points += face->GetWire(j)->GetEdge(k)->GetPCurve(face.get(), face->GetWire(j)->GetEdgeOrientation(k))->ParametersNb() - 1.0;
        }
        around += points;
        squares[i] += flat ? points * points : 0.0;
      }
      // Flat faces take about a triangle per point around them.
      planned.all += inside[i] + around;
      if (algos->exact && flat && around > MANY_AROUND) {
        algos->in_few_cells.insert(face.get());
      }
    }
    planned.at_once = largest(inside);
    planned.guessed = guessed > planned.all / 2.0;
    if (largest(squares) > limits.squared) {
      planned.all = planned.at_once = RealLast();
      return false;
    }
    if (planned.all > limits.most) {
      return false;
    }
    const double row_share = fair_share(rows, limits.coarser_from);
    for (size_t i = 0; i < kernel.size(); ++i) {
      if (rows[i] > 0.0) {
        const IMeshData::IFaceHandle &face = model->GetFace(static_cast<int>(i));
        face->SetDeflection(bends_of(face, parameters.Angle).coarsened(parameters.Deflection, row_share));
      }
    }
    return BRepMesh_FaceDiscret::performInternal(model, parameters, range);
  }
};

class BoundedEdges : public BRepMesh_EdgeDiscret {
  // Whether the face of `curve` holds points of `edge` made at `deflection`.
  static bool holds(const IMeshData::IEdgeHandle &edge, const IMeshData::IPCurveHandle &curve, double deflection) {
    TopLoc_Location location;
    const occ::handle<Poly_Triangulation> &mesh = BRep_Tool::Triangulation(curve->GetFace()->GetFace(), location);
    if (mesh.IsNull()) {
      return false;
    }
    const occ::handle<Poly_PolygonOnTriangulation> &points =
        BRep_Tool::PolygonOnTriangulation(edge->GetEdge(), mesh, location);
    return !points.IsNull() && points->HasParameters() &&
           BRepMesh_Deflection::IsConsistent(points->Deflection(), deflection, false);
  }

  // Puts fewer points on `edge` when it got too many.
  static void coarsen(const IMeshData::IEdgeHandle &edge, const IMeshTools_Parameters &parameters) {
    const double points = edge->GetCurve()->ParametersNb();
    if (points <= MOST_EDGE_POINTS || edge->IsFree() || edge->IsSet(IMeshData_Failure)) {
      return;
    }
    const double deflection = parameters.Deflection * std::pow(points / MOST_EDGE_POINTS, 2);
    occ::handle<IMeshTools_CurveTessellator> coarser;
    for (int i = 0; i < edge->PCurvesNb(); ++i) {
      const IMeshData::IPCurveHandle &curve = edge->GetPCurve(i);
      if (holds(edge, curve, parameters.Deflection)) {
        return;
      }
      if (coarser.IsNull() && holds(edge, curve, deflection)) {
        // The kernel wanted finer ones and would mesh every face at the edge again.
        coarser = CreateEdgeTessellationExtractor(edge, curve->GetFace());
        edge->UnsetStatus(IMeshData_Outdated);
      }
    }
    edge->SetDeflection(deflection);
    edge->Clear(false);
    if (coarser.IsNull()) {
      const IMeshData::IPCurveHandle &curve = edge->GetPCurve(0);
      coarser = CreateEdgeTessellator(edge, curve->GetOrientation(), curve->GetFace(), parameters);
    }
    Tessellate3d(edge, coarser, true);
    Tessellate2d(edge, true);
  }

protected:
  bool performInternal(const occ::handle<IMeshData_Model> &model, const IMeshTools_Parameters &parameters,
                       const Message_ProgressRange &range) override {
    if (!BRepMesh_EdgeDiscret::performInternal(model, parameters, range)) {
      return false;
    }
    OSD_Parallel::For(
        0, model->EdgesNb(),
        [&](int i) {
          const IMeshData::IEdgeHandle &edge = model->GetEdge(i);
          try {
            coarsen(edge, parameters);
          } catch (const Standard_Failure &) {
            edge->SetStatus(IMeshData_Failure);
          }
        },
        !parameters.InParallel);
    return true;
  }
};

void mesh_in(const occ::handle<BRepMesh_Context> &context, const TopoDS_Shape &shape,
             const IMeshTools_Parameters &parameters) {
  BRepMesh_IncrementalMesh mesher;
  mesher.ChangeParameters() = parameters;
  mesher.SetShape(shape);
  mesher.Perform(context);
}
} // namespace

void mesh_bounded(const TopoDS_Shape &shape, const IMeshTools_Parameters &parameters) {
  const occ::handle<BRepMesh_Context> context = new BRepMesh_Context(parameters.MeshAlgo);
  context->SetEdgeDiscret(new BoundedEdges);
  context->SetFaceDiscret(new BoundedFaces({MOST_TRIANGLES, MOST_TRIANGLES, RealLast(), RealLast()}));
  mesh_in(context, shape, parameters);
}

PlannedMesh mesh_exact(const TopoDS_Shape &shape, const IMeshTools_Parameters &parameters, double most) {
  const occ::handle<BRepMesh_Context> context = new BRepMesh_Context(parameters.MeshAlgo);
  const occ::handle<BoundedFaces> faces = new BoundedFaces({UNEVEN_EXACT, RealLast(), most, MOST_SQUARED_EXACT});
  context->SetFaceDiscret(faces);
  mesh_in(context, shape, parameters);
  return faces->planned;
}
