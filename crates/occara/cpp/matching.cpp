#include "matching.hpp"
#include "BOPTools_AlgoTools3D.hxx"
#include "BRepAdaptor_Curve.hxx"
#include "BRepAdaptor_Surface.hxx"
#include "BRepBndLib.hxx"
#include "BRepTools.hxx"
#include "BRepTopAdaptor_FClass2d.hxx"
#include "BRep_Tool.hxx"
#include "Bnd_Box.hxx"
#include "IntTools_Context.hxx"
#include "Precision.hxx"
#include "ShapeAnalysis_Curve.hxx"
#include "ShapeAnalysis_Surface.hxx"
#include "TopExp.hxx"
#include "TopoDS.hxx"
#include <algorithm>
#include <map>
#include <memory>
#include <optional>
#include <set>

namespace occara::shape {
namespace {

// How far normals at one point may lean apart on one surface, as 1 minus their cosine.
constexpr double SAME_NORMAL = 1e-6;

struct Sample {
  gp_Pnt point;
  gp_Dir normal;
};

struct Side {
  double low;
  double high;
};

// A subshape's extent, which only candidates that overlap it can match.
struct Extent {
  Side sides[3];

  Extent(const Bnd_Box &box, double tolerance) {
    if (box.IsVoid()) {
      for (Side &side : sides) {
        side = {1.0, -1.0};
      }
      return;
    }
    box.Get(sides[0].low, sides[1].low, sides[2].low, sides[0].high,
            sides[1].high, sides[2].high);
    for (Side &side : sides) {
      side.low -= tolerance;
      side.high += tolerance;
    }
  }

  bool overlaps(const Extent &other) const {
    for (int i = 0; i < 3; ++i) {
      if (sides[i].high < other.sides[i].low ||
          other.sides[i].high < sides[i].low) {
        return false;
      }
    }
    return true;
  }
};

class FacePlace {
public:
  FacePlace(const TopoDS_Face &face, double tolerance)
      : extent(box_of(face), tolerance), face(face),
        surface(BRep_Tool::Surface(face)),
        kind(BRepAdaptor_Surface(face, false).GetType()),
        analysis(new ShapeAnalysis_Surface(surface)),
        inside(new BRepTopAdaptor_FClass2d(face, Precision::PConfusion())),
        tolerance(tolerance) {
    double u_min, u_max, v_min, v_max;
    BRepTools::UVBounds(face, u_min, u_max, v_min, v_max);
    for (const int steps : {5, 16}) {
      for (int i = 0; i < steps; ++i) {
        for (int j = 0; j < steps; ++j) {
          const gp_Pnt2d at(u_min + (u_max - u_min) * (i + 0.5) / steps,
                            v_min + (v_max - v_min) * (j + 0.5) / steps);
          if (inside->Perform(at) == TopAbs_IN) {
            add_sample(at);
          }
        }
      }
      if (!samples.empty()) {
        return;
      }
    }
    gp_Pnt point;
    gp_Pnt2d at;
    const Handle(IntTools_Context) context = new IntTools_Context();
    if (BOPTools_AlgoTools3D::PointInFace(face, point, at, context) == 0) {
      add_sample(at);
    }
  }

  bool matches(const FacePlace &other) const {
    if (kind != other.kind || samples.empty() || other.samples.empty() ||
        !extent.overlaps(other.extent)) {
      return false;
    }
    bool overlap = false;
    return lies_on(other, overlap) && other.lies_on(*this, overlap) && overlap;
  }

  Extent extent;

private:
  static Bnd_Box box_of(const TopoDS_Face &face) {
    Bnd_Box box;
    BRepBndLib::Add(face, box, false);
    return box;
  }

  std::optional<gp_Dir> normal(const gp_Pnt2d &at) const {
    gp_Pnt point;
    gp_Vec along_u, along_v;
    surface->D1(at.X(), at.Y(), point, along_u, along_v);
    gp_Vec normal = along_u.Crossed(along_v);
    if (normal.Magnitude() < gp::Resolution()) {
      return {};
    }
    return gp_Dir(face.Orientation() == TopAbs_REVERSED ? normal.Reversed()
                                                        : normal);
  }

  void add_sample(const gp_Pnt2d &at) {
    if (const auto outward = normal(at)) {
      samples.push_back({surface->Value(at.X(), at.Y()), *outward});
    }
  }

  // Whether every sample lies on the surface of `other`. Sets `overlap` when one lies in its face.
  bool lies_on(const FacePlace &other, bool &overlap) const {
    for (const Sample &sample : samples) {
      const gp_Pnt2d at =
          other.analysis->ValueOfUV(sample.point, Precision::Confusion());
      if (other.surface->Value(at.X(), at.Y()).Distance(sample.point) >
          tolerance) {
        return false;
      }
      const auto outward = other.normal(at);
      if (!outward || outward->Dot(sample.normal) < 1.0 - SAME_NORMAL) {
        return false;
      }
      overlap = overlap || other.inside->Perform(at) == TopAbs_IN;
    }
    return true;
  }

  TopoDS_Face face;
  Handle(Geom_Surface) surface;
  GeomAbs_SurfaceType kind;
  Handle(ShapeAnalysis_Surface) analysis;
  std::unique_ptr<BRepTopAdaptor_FClass2d> inside;
  double tolerance;
  std::vector<Sample> samples;
};

class EdgePlace {
public:
  EdgePlace(const TopoDS_Edge &edge, double tolerance)
      : extent(box_of(edge), tolerance), tolerance(tolerance) {
    if (BRep_Tool::Degenerated(edge)) {
      return;
    }
    curve.emplace(edge);
    const double first = curve->FirstParameter();
    const double last = curve->LastParameter();
    for (int i = 0; i <= 6; ++i) {
      samples.push_back(curve->Value(first + (last - first) * i / 6));
    }
  }

  bool matches(const EdgePlace &other) const {
    if (!curve || !other.curve ||
        curve->GetType() != other.curve->GetType() ||
        !extent.overlaps(other.extent)) {
      return false;
    }
    const auto near = [&](const gp_Pnt &a, const gp_Pnt &b) {
      return a.Distance(b) <= tolerance;
    };
    const gp_Pnt &start = other.samples.front();
    const gp_Pnt &end = other.samples.back();
    const bool ends =
        (near(samples.front(), start) && near(samples.back(), end)) ||
        (near(samples.front(), end) && near(samples.back(), start));
    // A closed curve may start anywhere on itself.
    const bool closed = near(samples.front(), samples.back()) && near(start, end);
    return (ends || closed) && lies_on(other) && other.lies_on(*this);
  }

  Extent extent;

private:
  static Bnd_Box box_of(const TopoDS_Edge &edge) {
    Bnd_Box box;
    if (!BRep_Tool::Degenerated(edge)) {
      BRepBndLib::Add(edge, box, false);
    }
    return box;
  }

  bool lies_on(const EdgePlace &other) const {
    ShapeAnalysis_Curve analysis;
    return std::all_of(samples.begin(), samples.end(), [&](const gp_Pnt &p) {
      gp_Pnt nearest;
      double parameter = 0.0;
      return analysis.Project(*other.curve, p, Precision::Confusion(), nearest,
                              parameter) <= tolerance;
    });
  }

  double tolerance;
  std::optional<BRepAdaptor_Curve> curve;
  std::vector<gp_Pnt> samples;
};

class VertexPlace {
public:
  VertexPlace(const TopoDS_Vertex &vertex, double tolerance)
      : extent(box_of(vertex), tolerance), point(BRep_Tool::Pnt(vertex)),
        tolerance(tolerance) {}

  bool matches(const VertexPlace &other) const {
    return point.Distance(other.point) <= tolerance;
  }

  Extent extent;

private:
  static Bnd_Box box_of(const TopoDS_Vertex &vertex) {
    Bnd_Box box;
    box.Add(BRep_Tool::Pnt(vertex));
    return box;
  }

  gp_Pnt point;
  double tolerance;
};

using Pairs = std::vector<std::pair<size_t, size_t>>;

// `pairs` without those that share a side with another one.
Pairs only_partners(const Pairs &pairs) {
  std::map<size_t, int> before, after;
  for (const auto &[a, b] : pairs) {
    ++before[a];
    ++after[b];
  }
  Pairs only;
  for (const auto &[a, b] : pairs) {
    if (before[a] == 1 && after[b] == 1) {
      only.push_back({a, b});
    }
  }
  return only;
}

template <typename Place>
Pairs same_places(const std::vector<Place> &before,
                  const std::vector<Place> &after) {
  std::vector<size_t> order(after.size());
  double widest = 0.0;
  for (size_t i = 0; i < after.size(); ++i) {
    order[i] = i;
    const Side &side = after[i].extent.sides[0];
    widest = std::max(widest, side.high - side.low);
  }
  const auto low = [&](size_t i) { return after[i].extent.sides[0].low; };
  std::sort(order.begin(), order.end(),
            [&](size_t a, size_t b) { return low(a) < low(b); });
  Pairs pairs;
  for (size_t i = 0; i < before.size(); ++i) {
    const Side &side = before[i].extent.sides[0];
    auto it = std::lower_bound(
        order.begin(), order.end(), side.low - widest,
        [&](size_t index, double value) { return low(index) < value; });
    for (; it != order.end() && low(*it) <= side.high; ++it) {
      if (before[i].matches(after[*it])) {
        pairs.push_back({i, *it});
      }
    }
  }
  return only_partners(pairs);
}

// Faces, edges and vertices of a shape in the order of their iterators.
struct Subshapes {
  std::vector<TopoDS_Face> faces;
  std::vector<TopoDS_Edge> edges;
  std::vector<TopoDS_Vertex> vertices;
  // The faces around each edge.
  std::vector<std::set<size_t>> around;

  explicit Subshapes(const Shape &shape) {
    std::map<const void *, std::vector<std::pair<TopoDS_Edge, size_t>>> index;
    for (EdgeIterator it = EdgeIterator::create(shape); it.more();) {
      edges.push_back(it.next().edge);
      index[edges.back().TShape().get()].push_back(
          {edges.back(), edges.size() - 1});
    }
    around.resize(edges.size());
    for (FaceIterator it = FaceIterator::create(shape); it.more();) {
      faces.push_back(it.next().face);
      for (TopExp_Explorer in(faces.back(), TopAbs_EDGE); in.More();
           in.Next()) {
        const auto found = index.find(in.Current().TShape().get());
        if (found == index.end()) {
          continue;
        }
        for (const auto &[edge, position] : found->second) {
          if (edge.IsSame(in.Current())) {
            around[position].insert(faces.size() - 1);
          }
        }
      }
    }
    for (VertexIterator it = VertexIterator::create(shape); it.more();) {
      vertices.push_back(it.next().vertex);
    }
  }
};

template <typename Place, typename Sub>
std::vector<Place> places(const std::vector<Sub> &subshapes, double tolerance) {
  std::vector<Place> places;
  places.reserve(subshapes.size());
  for (const Sub &sub : subshapes) {
    places.emplace_back(sub, tolerance);
  }
  return places;
}

// The edges between two paired faces, for those that lie in no other pair.
void pair_between_faces(const Subshapes &before, const Subshapes &after,
                        const Pairs &faces, Pairs &edges) {
  std::map<size_t, size_t> kept(faces.begin(), faces.end());
  using Around = std::set<size_t>;
  std::map<Around, std::vector<size_t>> there;
  for (size_t i = 0; i < after.edges.size(); ++i) {
    if (after.around[i].size() == 2) {
      there[after.around[i]].push_back(i);
    }
  }
  std::map<Around, std::vector<size_t>> here;
  for (size_t i = 0; i < before.edges.size(); ++i) {
    Around moved;
    for (const size_t face : before.around[i]) {
      if (const auto found = kept.find(face); found != kept.end()) {
        moved.insert(found->second);
      }
    }
    if (before.around[i].size() == 2 && moved.size() == 2) {
      here[moved].push_back(i);
    }
  }
  std::set<size_t> before_paired, after_paired;
  for (const auto &[a, b] : edges) {
    before_paired.insert(a);
    after_paired.insert(b);
  }
  for (const auto &[around, old] : here) {
    const auto found = there.find(around);
    if (old.size() == 1 && found != there.end() && found->second.size() == 1 &&
        !before_paired.count(old[0]) && !after_paired.count(found->second[0])) {
      edges.push_back({old[0], found->second[0]});
    }
  }
}

// The edges without a length, like the tip of a cone, at the same point of two paired faces.
void pair_degenerated(const Subshapes &before, const Subshapes &after,
                      const Pairs &faces, double tolerance, Pairs &edges) {
  using Points = std::vector<std::pair<size_t, gp_Pnt>>;
  const auto points = [](const Subshapes &shapes) {
    std::map<size_t, Points> of_faces;
    for (size_t i = 0; i < shapes.edges.size(); ++i) {
      if (BRep_Tool::Degenerated(shapes.edges[i])) {
        const gp_Pnt at =
            BRep_Tool::Pnt(TopExp::FirstVertex(shapes.edges[i]));
        for (const size_t face : shapes.around[i]) {
          of_faces[face].push_back({i, at});
        }
      }
    }
    return of_faces;
  };
  auto here = points(before), there = points(after);
  Pairs found;
  for (const auto &[old, now] : faces) {
    for (const auto &[a, from] : here[old]) {
      for (const auto &[b, to] : there[now]) {
        if (from.Distance(to) <= tolerance) {
          found.push_back({a, b});
        }
      }
    }
  }
  for (const auto &pair : only_partners(found)) {
    edges.push_back(pair);
  }
}

std::vector<size_t> flattened(const Pairs &pairs) {
  std::vector<size_t> flat;
  flat.reserve(pairs.size() * 2);
  for (const auto &[a, b] : pairs) {
    flat.push_back(a);
    flat.push_back(b);
  }
  return flat;
}

} // namespace

Matches Matches::between(const Shape &before, const Shape &after,
                         double tolerance) {
  const Subshapes old_shapes(before);
  const Subshapes new_shapes(after);
  const Pairs faces =
      same_places(places<FacePlace>(old_shapes.faces, tolerance),
                  places<FacePlace>(new_shapes.faces, tolerance));
  Matches matches;
  matches.faces = flattened(faces);
  if (faces.empty()) {
    return matches;
  }
  Pairs edges = same_places(places<EdgePlace>(old_shapes.edges, tolerance),
                            places<EdgePlace>(new_shapes.edges, tolerance));
  pair_between_faces(old_shapes, new_shapes, faces, edges);
  pair_degenerated(old_shapes, new_shapes, faces, tolerance, edges);
  matches.edges = flattened(edges);
  matches.vertices = flattened(
      same_places(places<VertexPlace>(old_shapes.vertices, tolerance),
                  places<VertexPlace>(new_shapes.vertices, tolerance)));
  return matches;
}

} // namespace occara::shape
