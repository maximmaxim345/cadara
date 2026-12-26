#include "shape.hpp"

#include <BRepAdaptor_Curve.hxx>
#include <BRepLib.hxx>
#include <BRepTools.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <ElCLib.hxx>
#include <ElSLib.hxx>
#include <Geom2d_Curve.hxx>
#include <Geom2d_TrimmedCurve.hxx>
#include <GeomAPI_IntSS.hxx>
#include <GeomAPI_ProjectPointOnCurve.hxx>
#include <GeomAdaptor_Surface.hxx>
#include <GeomConvert.hxx>
#include <GeomConvert_CompCurveToBSplineCurve.hxx>
#include <GeomProjLib.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Geom_Circle.hxx>
#include <Geom_Ellipse.hxx>
#include <Geom_Line.hxx>
#include <Geom_RectangularTrimmedSurface.hxx>
#include <Geom_Surface.hxx>
#include <Geom_TrimmedCurve.hxx>
#include <Precision.hxx>
#include <ShapeAnalysis_Surface.hxx>
#include <ShapeConstruct_ProjectCurveOnSurface.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Iterator.hxx>
#include <gp_Mat.hxx>
#include <algorithm>
#include <cmath>
#include <optional>
#include <vector>

namespace occara::shape {

namespace {
// How far a corner may lie from the faces and curves that meet in it.
constexpr double ON = 1.e-6;
// The motion is followed in this many steps, so a corner stays on its side of a round face.
constexpr int STEPS = 16;

using Ancestors =
    NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher>;

[[noreturn]] void refuse(const char *why) { throw StdFail_NotDone(why); }

// A move along `axis` by `amount`, or a turn about it by that angle.
struct Motion {
  gp_Ax1 axis;
  double amount;
  bool turns;

  gp_Trsf at(double share) const {
    gp_Trsf trsf;
    if (turns) {
      trsf.SetRotation(axis, amount * share);
    } else {
      trsf.SetTranslation(gp_Vec(axis.Direction()) * (amount * share));
    }
    return trsf;
  }
};

occ::handle<Geom_Curve> untrimmed(occ::handle<Geom_Curve> curve) {
  while (const auto trimmed = occ::down_cast<Geom_TrimmedCurve>(curve)) {
    curve = trimmed->BasisCurve();
  }
  return curve;
}

occ::handle<Geom_Surface> untrimmed(occ::handle<Geom_Surface> surface) {
  while (const auto trimmed = occ::down_cast<Geom_RectangularTrimmedSurface>(surface)) {
    surface = trimmed->BasisSurface();
  }
  return surface;
}

template <class T> occ::handle<T> carried(const occ::handle<T> &geometry, const gp_Trsf &trsf) {
  return occ::down_cast<T>(geometry->Transformed(trsf));
}

// Projects points onto an unbounded surface, from the last projection when it has no formula.
class Projector {
public:
  explicit Projector(const occ::handle<Geom_Surface> &surface)
      : surface(surface), adaptor(surface), free(new ShapeAnalysis_Surface(surface)) {}

  gp_Pnt2d uv(const gp_Pnt &point) {
    double u = 0.0, v = 0.0;
    switch (adaptor.GetType()) {
    case GeomAbs_Plane:
      ElSLib::Parameters(adaptor.Plane(), point, u, v);
      return {u, v};
    case GeomAbs_Cylinder:
      ElSLib::Parameters(adaptor.Cylinder(), point, u, v);
      return {u, v};
    case GeomAbs_Cone:
      ElSLib::Parameters(adaptor.Cone(), point, u, v);
      return {u, v};
    case GeomAbs_Sphere:
      ElSLib::Parameters(adaptor.Sphere(), point, u, v);
      return {u, v};
    case GeomAbs_Torus:
      ElSLib::Parameters(adaptor.Torus(), point, u, v);
      return {u, v};
    default:
      last = last ? free->NextValueOfUV(*last, point, Precision::Confusion())
                  : free->ValueOfUV(point, Precision::Confusion());
      return *last;
    }
  }

  // The nearest point of the surface and the normal there, or nothing at a point without one.
  std::optional<std::pair<gp_Pnt, gp_Dir>> nearest(const gp_Pnt &point) {
    const gp_Pnt2d at = uv(point);
    gp_Pnt foot;
    gp_Vec du, dv;
    surface->D1(at.X(), at.Y(), foot, du, dv);
    const gp_Vec normal = du.Crossed(dv);
    if (normal.Magnitude() < 1.e-14 * (1.0 + du.Magnitude() * dv.Magnitude())) {
      return std::nullopt;
    }
    return std::make_pair(foot, gp_Dir(normal));
  }

  double distance(const gp_Pnt &point) {
    const gp_Pnt2d at = uv(point);
    return surface->Value(at.X(), at.Y()).Distance(point);
  }

  const occ::handle<Geom_Surface> surface;

private:
  GeomAdaptor_Surface adaptor;
  occ::handle<ShapeAnalysis_Surface> free;
  std::optional<gp_Pnt2d> last;
};

std::optional<double> parameter_on(const occ::handle<Geom_Curve> &curve, const gp_Pnt &point) {
  const GeomAPI_ProjectPointOnCurve projection(point, curve);
  std::optional<double> best;
  double distance = Precision::Infinite();
  if (projection.NbPoints() > 0) {
    best = projection.LowerDistanceParameter();
    distance = projection.LowerDistance();
  }
  for (const double end : {curve->FirstParameter(), curve->LastParameter()}) {
    if (!Precision::IsInfinite(end) && curve->Value(end).Distance(point) < distance) {
      best = end;
      distance = curve->Value(end).Distance(point);
    }
  }
  return best;
}

// Whether `curve` between two parameters lies on `surface` as well as before once `with` and `under` moved the two.
bool lies_on(const occ::handle<Geom_Curve> &curve, double from, double to, const gp_Trsf &with,
             const occ::handle<Geom_Surface> &surface, const gp_Trsf &under) {
  Projector before(surface), after(carried(surface, under));
  constexpr int SAMPLES = 8;
  for (int i = 0; i <= SAMPLES; ++i) {
    const gp_Pnt at = curve->Value(from + (to - from) * i / SAMPLES);
    if (after.distance(at.Transformed(with)) > before.distance(at) + ON) {
      return false;
    }
  }
  return true;
}

// The shares of a motion that tell a slide, so a half turn onto itself is none.
constexpr double SHARES[] = {0.37, 1.0};

double nearest_turn(double value, double to, double period) {
  return value + period * std::round((to - value) / period);
}

// What a corner lies on: a face, a curve that stays the edge it was, or a plane that holds a sample in place.
struct Hold {
  Projector *surface = nullptr;
  occ::handle<Geom_Curve> curve;
  std::optional<std::pair<gp_Pnt, gp_Dir>> plane;
};

// Moves `point` onto everything in `holds` and returns how far it misses the worst of them.
double settle(gp_Pnt &point, const std::vector<Hold> &holds) {
  double worst = 0.0;
  for (int round = 0; round < 60; ++round) {
    gp_Mat sum(0, 0, 0, 0, 0, 0, 0, 0, 0);
    gp_XYZ rest(0, 0, 0);
    worst = 0.0;
    const auto pull = [&](const gp_XYZ &direction, double away) {
      for (int row = 1; row <= 3; ++row) {
        for (int column = 1; column <= 3; ++column) {
          sum(row, column) += direction.Coord(row) * direction.Coord(column);
        }
      }
      rest -= direction * away;
    };
    for (const Hold &hold : holds) {
      if (hold.surface != nullptr) {
        const auto held = hold.surface->nearest(point);
        if (!held) {
          continue;
        }
        const gp_XYZ gap = point.XYZ() - held->first.XYZ();
        const double away = gap.Dot(held->second.XYZ());
        pull(held->second.XYZ(), away);
        worst = std::max(worst, gap.Modulus());
      } else if (!hold.curve.IsNull()) {
        const auto at = parameter_on(hold.curve, point);
        if (!at) {
          continue;
        }
        gp_Pnt foot;
        gp_Vec tangent;
        hold.curve->D1(*at, foot, tangent);
        const gp_XYZ gap = point.XYZ() - foot.XYZ();
        const gp_Ax2 across(foot, gp_Dir(tangent));
        pull(across.XDirection().XYZ(), gap.Dot(across.XDirection().XYZ()));
        pull(across.YDirection().XYZ(), gap.Dot(across.YDirection().XYZ()));
        worst = std::max(worst, gap.Modulus());
      } else if (hold.plane) {
        const double away =
            (point.XYZ() - hold.plane->first.XYZ()).Dot(hold.plane->second.XYZ());
        pull(hold.plane->second.XYZ(), away);
        worst = std::max(worst, std::abs(away));
      }
    }
    for (int i = 1; i <= 3; ++i) {
      sum(i, i) += 1.e-10;
    }
    const gp_XYZ step = rest.Multiplied(sum.Inverted());
    point.SetXYZ(point.XYZ() + step);
    if (step.Modulus() < 1.e-12) {
      break;
    }
  }
  return worst;
}

// Rebuilds a solid with some faces moved rigidly. The others keep their surface and are cut or grown to meet them,
// so every face, edge and corner becomes exactly one.
class FaceMove : public BRepBuilderAPI_MakeShape {
public:
  FaceMove(const TopoDS_Shape &solid, const ShapeList &picked, const Motion &motion)
      : solid(solid), motion(motion) {
    for (const auto &face : picked.shapes) {
      moved.Add(face.shape);
    }
  }

  void Build(const Message_ProgressRange & = Message_ProgressRange()) override {
    if (IsDone()) {
      return;
    }
    TopExp::MapShapesAndUniqueAncestors(solid, TopAbs_EDGE, TopAbs_FACE, faces_of_edge);
    TopExp::MapShapesAndUniqueAncestors(solid, TopAbs_VERTEX, TopAbs_FACE, faces_of_corner);
    TopExp::MapShapesAndUniqueAncestors(solid, TopAbs_VERTEX, TopAbs_EDGE, edges_of_corner);
    try {
      build(false);
    } catch (const SeamCrossed &) {
      try {
        build(true);
      } catch (const SeamCrossed &) {
        refuse("a moved face runs over the seam of a round one");
      }
    }
    Done();
  }

  const NCollection_List<TopoDS_Shape> &Generated(const TopoDS_Shape &) override {
    myGenerated.Clear();
    return myGenerated;
  }

  const NCollection_List<TopoDS_Shape> &Modified(const TopoDS_Shape &sub) override {
    images.Clear();
    if (const TopoDS_Shape *image = made.Seek(sub)) {
      images.Append(image->Oriented(sub.Orientation()));
    }
    return images;
  }

  bool IsDeleted(const TopoDS_Shape &sub) override { return !made.IsBound(sub); }

private:
  static constexpr int NONE = -1;

  // A hole moved around a shaft came to lie over the line where the round face starts and ends.
  struct SeamCrossed {};

  enum class Role {
    Still,
    Picked,
    // A round face that stays, but turns on its own axis so the line where it starts and ends follows the picked ones.
    Spun,
  };

  // The corner the seam of a round face follows, or the spun face it turns with.
  struct Spin {
    int leader = NONE;
    int corner = NONE;
    gp_Pnt rest, now;
    double angle = 0.0;
  };

  struct FaceState {
    TopoDS_Face face;
    Role role;
    // The surface in world space, at rest and where the motion is.
    occ::handle<Geom_Surface> rest;
    std::unique_ptr<Projector> now;
    std::optional<Spin> spin;
    // Where the motion took the face.
    gp_Trsf trsf;
    // Where the seam its other edges must not cross lies on the surface, around its axis and along it.
    std::optional<std::pair<double, double>> seam_u, seam_v;
    std::vector<int> seam_corners;
    std::optional<gp_Ax1> axis;
  };

  struct EdgeState {
    TopoDS_Edge edge;
    std::vector<int> faces;
    // The face the curve of the edge moves with, or `NONE` where two faces meet in a new curve.
    int carrier = NONE;
    bool degenerate = false;
    bool closed = false;
    int first = 0, last = 0;
    occ::handle<Geom_Curve> rest, now;
    // The parameters of the ends on `now`.
    double from = 0.0, to = 0.0;
    // A point between the ends and the direction of the edge there.
    gp_Pnt middle;
    gp_Dir along;
    // Where the middle lies on each face, without a jump at the seam.
    std::vector<gp_Pnt2d> uv;
  };

  struct CornerState {
    TopoDS_Vertex vertex;
    bool any_moved = false;
    // The face the corner moves with when all faces around it move alike.
    int carrier = NONE;
    gp_Pnt rest, now;
    double room = ON;
  };

  void build(bool spin_all) {
    faces.clear();
    edges.clear();
    corners.clear();
    surfaces.clear();
    face_index.Clear();
    made.Clear();
    read_faces(spin_all);
    read_edges();
    read_corners();
    for (int step = 1; step <= STEPS; ++step) {
      follow(static_cast<double>(step - 1) / STEPS, static_cast<double>(step) / STEPS);
    }
    build_corners();
    build_edges();
    myShape = rebuilt(solid);
  }

  void read_faces(bool spin_all) {
    for (TopExp_Explorer it(solid, TopAbs_FACE); it.More(); it.Next()) {
      if (face_index.Contains(it.Current())) {
        continue;
      }
      face_index.Add(it.Current());
      FaceState face;
      // The kernel hands out the two curves of a seam swapped for a reversed face.
      face.face = TopoDS::Face(it.Current().Oriented(TopAbs_FORWARD));
      face.role = moved.Contains(face.face) ? Role::Picked : Role::Still;
      face.rest = untrimmed(BRep_Tool::Surface(face.face));
      face.now = std::make_unique<Projector>(face.rest);
      if (face.role == Role::Still) {
        read_seam(face);
        read_spin(face, spin_all);
      }
      faces.push_back(std::move(face));
    }
    join_spins();
  }

  void read_seam(FaceState &face) const {
    for (TopExp_Explorer it(face.face, TopAbs_EDGE); it.More(); it.Next()) {
      const TopoDS_Edge &edge = TopoDS::Edge(it.Current());
      if (!BRep_Tool::IsClosed(edge, face.face)) {
        continue;
      }
      double from = 0.0, to = 0.0;
      const auto one = BRep_Tool::CurveOnSurface(edge, face.face, from, to);
      const auto other = BRep_Tool::CurveOnSurface(TopoDS::Edge(edge.Reversed()), face.face, from, to);
      const gp_Pnt2d low = one->Value(from), high = other->Value(from);
      const gp_Vec2d run(low, one->Value(to));
      if (std::abs(run.X()) < std::abs(run.Y())) {
        face.seam_u = std::minmax({low.X(), high.X()});
      } else {
        face.seam_v = std::minmax({low.Y(), high.Y()});
      }
      for (TopExp_Explorer end(edge, TopAbs_VERTEX); end.More(); end.Next()) {
        face.seam_corners.push_back(faces_of_corner.FindIndex(end.Current()) - 1);
      }
    }
    const GeomAdaptor_Surface adaptor(face.rest);
    switch (adaptor.GetType()) {
    case GeomAbs_Cylinder:
      face.axis = adaptor.Cylinder().Axis();
      break;
    case GeomAbs_Cone:
      face.axis = adaptor.Cone().Axis();
      break;
    case GeomAbs_Sphere:
      face.axis = adaptor.Sphere().Position().Axis();
      break;
    case GeomAbs_Torus:
      face.axis = adaptor.Torus().Axis();
      break;
    default:
      break;
    }
  }

  // Lets a still round face spin when a picked one reaches its seam, or when any touches it with `all`.
  void read_spin(FaceState &face, bool all) const {
    if (!face.axis || !face.seam_u) {
      return;
    }
    for (TopExp_Explorer it(face.face, TopAbs_VERTEX); it.More(); it.Next()) {
      const int corner = faces_of_corner.FindIndex(it.Current()) - 1;
      const auto &on_seam = face.seam_corners;
      if (!all && std::find(on_seam.begin(), on_seam.end(), corner) == on_seam.end()) {
        continue;
      }
      const auto &around = faces_of_corner(corner + 1);
      if (std::any_of(around.begin(), around.end(), [&](const TopoDS_Shape &f) { return moved.Contains(f); })) {
        const gp_Pnt at = BRep_Tool::Pnt(TopoDS::Vertex(it.Current()));
        face.spin = Spin{NONE, corner, at, at};
        face.role = Role::Spun;
        return;
      }
    }
  }

  // Turns the round faces whose seams run on from the one of a spun face, like a chamfer at the end of a shaft, with it.
  void join_spins() {
    std::vector<bool> joined(faces.size());
    for (size_t leader = 0; leader < faces.size(); ++leader) {
      if (faces[leader].role != Role::Spun || joined[leader]) {
        continue;
      }
      joined[leader] = true;
      const gp_Lin line(*faces[leader].axis);
      std::vector<size_t> run = {leader};
      for (size_t next = 0; next < run.size(); ++next) {
        const std::vector<int> &ends = faces[run[next]].seam_corners;
        for (size_t i = 0; i < faces.size(); ++i) {
          FaceState &face = faces[i];
          if (joined[i] || face.role == Role::Picked || !face.axis || !face.seam_u ||
              !face.axis->IsParallel(line.Position(), ON) || line.Distance(face.axis->Location()) > ON ||
              std::find_first_of(ends.begin(), ends.end(), face.seam_corners.begin(), face.seam_corners.end()) ==
                  ends.end()) {
            continue;
          }
          joined[i] = true;
          face.role = Role::Spun;
          face.spin.emplace().leader = static_cast<int>(leader);
          run.push_back(i);
        }
      }
    }
  }

  // Turns the spun `face` to where the corner its seam follows comes to lie, `step` being the motion since the last time.
  void spin(FaceState &face, const gp_Trsf &step) {
    Spin &spin = *face.spin;
    spin.now.Transform(step);
    Projector itself(face.rest);
    std::vector<Hold> holds = {{&itself, {}, {}}};
    for (const Hold &hold : holds_of(spin.corner, Role::Picked)) {
      holds.push_back(hold);
    }
    if (settle(spin.now, holds) > corners[spin.corner].room) {
      refuse("a moved face leaves a round one");
    }
    const gp_Lin line(*face.axis);
    const auto arm = [&](const gp_Pnt &point) {
      return gp_Vec(ElCLib::Value(ElCLib::Parameter(line, point), line), point);
    };
    const gp_Vec from = arm(spin.rest), to = arm(spin.now);
    if (from.Magnitude() < ON || to.Magnitude() < ON) {
      refuse("a moved face passes the axis of a round one");
    }
    const double angle = from.AngleWithRef(to, gp_Vec(line.Direction()));
    spin.angle = nearest_turn(angle, spin.angle, 2.0 * M_PI);
    face.trsf.SetRotation(*face.axis, spin.angle);
  }

  // Whether the curve of `edge` moved with face `carrier` stays on face `other`.
  bool slides(const EdgeState &edge, int carrier, int other) {
    const auto trsf_of = [&](const FaceState &face, double share) {
      gp_Trsf trsf;
      if (face.role == Role::Picked) {
        trsf = motion.at(share);
      } else if (face.role == Role::Spun) {
        // How far it spins is not known yet, and any angle tells.
        trsf.SetRotation(*face.axis, share);
      }
      return trsf;
    };
    for (const double share : SHARES) {
      if (!lies_on(edge.rest, edge.from, edge.to, trsf_of(faces[carrier], share), faces[other].rest,
                   trsf_of(faces[other], share))) {
        return false;
      }
    }
    return true;
  }

  int carrier_of(const EdgeState &edge) {
    if (edge.faces.size() == 1) {
      return edge.faces[0];
    }
    const int one = edge.faces[0], other = edge.faces[1];
    if (faces[one].role == faces[other].role && faces[one].role != Role::Spun) {
      return one;
    }
    if (edge.degenerate) {
      refuse("a moved face meets another in a point");
    }
    const bool picked_first = faces[one].role == Role::Picked;
    for (const int carrier : {picked_first ? one : other, picked_first ? other : one}) {
      if (slides(edge, carrier, carrier == one ? other : one)) {
        return carrier;
      }
    }
    return NONE;
  }

  void read_edges() {
    for (int i = 1; i <= faces_of_edge.Extent(); ++i) {
      EdgeState edge;
      edge.edge = TopoDS::Edge(faces_of_edge.FindKey(i).Oriented(TopAbs_FORWARD));
      for (const TopoDS_Shape &face : faces_of_edge(i)) {
        edge.faces.push_back(face_index.FindIndex(face) - 1);
      }
      if (edge.faces.size() > 2) {
        refuse("more than two faces share an edge");
      }
      edge.degenerate = BRep_Tool::Degenerated(edge.edge);
      TopoDS_Vertex first, last;
      TopExp::Vertices(edge.edge, first, last);
      if (first.IsNull() || last.IsNull()) {
        refuse("an edge has no ends");
      }
      edge.first = faces_of_corner.FindIndex(first) - 1;
      edge.last = faces_of_corner.FindIndex(last) - 1;
      edge.closed = first.IsSame(last);
      if (!edge.degenerate) {
        double from = 0.0, to = 0.0;
        edge.rest = untrimmed(BRep_Tool::Curve(edge.edge, from, to));
        if (edge.rest.IsNull()) {
          refuse("an edge has no curve");
        }
        edge.from = from;
        edge.to = to;
        edge.now = edge.rest;
        gp_Vec tangent;
        edge.rest->D1((from + to) / 2.0, edge.middle, tangent);
        edge.along = gp_Dir(tangent);
        for (const int face : edge.faces) {
          edge.uv.push_back(uv_at_rest(edge.edge, faces[face], edge.middle));
        }
      }
      edge.carrier = carrier_of(edge);
      edges.push_back(std::move(edge));
    }
  }

  // Where the middle of `edge` lies on `face` as its curve there runs, which may be a turn away from the surface's own.
  static gp_Pnt2d uv_at_rest(const TopoDS_Edge &edge, const FaceState &face, const gp_Pnt &middle) {
    double from = 0.0, to = 0.0;
    const auto curve = BRep_Tool::CurveOnSurface(edge, face.face, from, to);
    return curve.IsNull() ? face.now->uv(middle) : curve->Value((from + to) / 2.0);
  }

  void read_corners() {
    for (int i = 1; i <= faces_of_corner.Extent(); ++i) {
      CornerState corner;
      corner.vertex = TopoDS::Vertex(faces_of_corner.FindKey(i));
      bool alike = true;
      for (const TopoDS_Shape &shape : faces_of_corner(i)) {
        const int face = face_index.FindIndex(shape) - 1;
        if (corner.carrier == NONE) {
          corner.carrier = face;
        }
        alike &= face == corner.carrier ||
                 (faces[face].role == faces[corner.carrier].role && faces[face].role != Role::Spun);
        corner.any_moved |= faces[face].role != Role::Still;
      }
      if (!alike) {
        corner.carrier = NONE;
      }
      corner.rest = corner.now = BRep_Tool::Pnt(corner.vertex);
      corner.room = std::max(ON, 2.0 * BRep_Tool::Tolerance(corner.vertex));
      corners.push_back(corner);
    }
  }

  // Takes faces, corners and edges on to `share` of the motion, from `last`.
  void follow(double last, double share) {
    const auto take = [&](Role role) {
      for (EdgeState &edge : edges) {
        if (edge.carrier != NONE && !edge.degenerate && faces[edge.carrier].role == role) {
          edge.now = carried(edge.rest, faces[edge.carrier].trsf);
        }
      }
    };
    for (FaceState &face : faces) {
      if (face.role == Role::Picked) {
        face.trsf = motion.at(share);
        face.now = std::make_unique<Projector>(carried(face.rest, face.trsf));
      }
    }
    take(Role::Picked);
    for (FaceState &face : faces) {
      if (face.role == Role::Spun && face.spin->leader == NONE) {
        spin(face, motion.at(share) * motion.at(last).Inverted());
      }
    }
    for (FaceState &face : faces) {
      if (face.role == Role::Spun) {
        if (face.spin->leader != NONE) {
          const FaceState &leader = faces[face.spin->leader];
          const bool along = face.axis->Direction().Dot(leader.axis->Direction()) > 0.0;
          face.trsf.SetRotation(*face.axis, along ? leader.spin->angle : -leader.spin->angle);
        }
        face.now = std::make_unique<Projector>(carried(face.rest, face.trsf));
      }
    }
    take(Role::Spun);
    std::vector<gp_Pnt> before;
    for (const CornerState &corner : corners) {
      before.push_back(corner.now);
    }
    for (size_t i = 0; i < corners.size(); ++i) {
      CornerState &corner = corners[i];
      if (corner.carrier != NONE) {
        corner.now = corner.rest.Transformed(faces[corner.carrier].trsf);
      } else if (settle(corner.now, holds_of(i)) > corner.room) {
        refuse("the faces around a corner no longer meet in one point");
      }
    }
    for (EdgeState &edge : edges) {
      if (!edge.degenerate) {
        follow_edge(edge, before);
      }
    }
  }

  // What `corner` lies on, only the faces with `role` and the edges they carry when one is given.
  std::vector<Hold> holds_of(size_t corner, std::optional<Role> role = std::nullopt) {
    std::vector<Hold> holds;
    for (const TopoDS_Shape &shape : faces_of_corner(static_cast<int>(corner) + 1)) {
      const FaceState &face = faces[face_index.FindIndex(shape) - 1];
      if (!role || face.role == *role) {
        holds.push_back({face.now.get(), {}, {}});
      }
    }
    const TopoDS_Shape &vertex = faces_of_corner.FindKey(static_cast<int>(corner) + 1);
    for (const TopoDS_Shape &shape : edges_of_corner.FindFromKey(vertex)) {
      const EdgeState &edge = edges[faces_of_edge.FindIndex(shape) - 1];
      if (!edge.degenerate && edge.carrier != NONE && (!role || faces[edge.carrier].role == *role)) {
        holds.push_back({nullptr, edge.now, {}});
      }
    }
    return holds;
  }

  void follow_edge(EdgeState &edge, const std::vector<gp_Pnt> &before) {
    const gp_Pnt &first = corners[edge.first].now;
    const gp_Pnt &last = corners[edge.last].now;
    if (edge.carrier == NONE) {
      const gp_Vec shift = (gp_Vec(before[edge.first], first) + gp_Vec(before[edge.last], last)) / 2.0;
      if (!edge.closed) {
        const gp_Vec old(before[edge.first], before[edge.last]), chord(first, last);
        if (chord.Magnitude() < Precision::Confusion() || chord.Dot(old) <= 0.0) {
          refuse("an edge would vanish");
        }
      }
      edge.middle.Translate(shift);
      const std::vector<Hold> holds = {{faces[edge.faces[0]].now.get(), {}, {}},
                                       {faces[edge.faces[1]].now.get(), {}, {}},
                                       {nullptr, {}, std::make_pair(edge.middle, edge.along)}};
      if (settle(edge.middle, holds) > 10.0 * ON) {
        refuse("two faces around the moved ones no longer meet");
      }
      const auto one = holds[0].surface->nearest(edge.middle);
      const auto other = holds[1].surface->nearest(edge.middle);
      if (!one || !other || one->second.IsParallel(other->second, 1.e-6)) {
        refuse("two faces around the moved ones no longer meet at an angle");
      }
      gp_Dir along = one->second.Crossed(other->second);
      if (along.Dot(edge.along) < 0.0) {
        along.Reverse();
      }
      edge.along = along;
    } else {
      const auto from = parameter_on(edge.now, first), to = parameter_on(edge.now, last);
      if (!from || !to) {
        refuse("a corner left its edge");
      }
      if (edge.now->IsPeriodic()) {
        const double period = edge.now->Period();
        edge.from = nearest_turn(*from, edge.from, period);
        edge.to = edge.closed ? edge.from + period : nearest_turn(*to, edge.to, period);
        if (edge.to - edge.from > period + Precision::PConfusion()) {
          refuse("an edge would run into itself");
        }
      } else if (!edge.closed) {
        edge.from = *from;
        edge.to = *to;
      }
      const double chord = edge.now->Value(edge.from).Distance(edge.now->Value(edge.to));
      if (edge.to <= edge.from || (!edge.closed && chord < Precision::Confusion())) {
        refuse("an edge would vanish");
      }
      gp_Vec tangent;
      edge.now->D1((edge.from + edge.to) / 2.0, edge.middle, tangent);
      edge.along = gp_Dir(tangent);
    }
    for (size_t i = 0; i < edge.faces.size(); ++i) {
      Projector &surface = *faces[edge.faces[i]].now;
      gp_Pnt2d at = surface.uv(edge.middle);
      if (surface.surface->IsUPeriodic()) {
        at.SetX(nearest_turn(at.X(), edge.uv[i].X(), surface.surface->UPeriod()));
      }
      if (surface.surface->IsVPeriodic()) {
        at.SetY(nearest_turn(at.Y(), edge.uv[i].Y(), surface.surface->VPeriod()));
      }
      edge.uv[i] = at;
    }
  }

  void build_corners() {
    for (const CornerState &corner : corners) {
      if (!corner.any_moved) {
        made.Bind(corner.vertex, corner.vertex);
        continue;
      }
      TopoDS_Vertex vertex;
      builder.MakeVertex(vertex, corner.now, BRep_Tool::Tolerance(corner.vertex));
      made.Bind(corner.vertex, vertex);
    }
  }

  TopoDS_Vertex corner_at(int index) const {
    return TopoDS::Vertex(made.Find(corners[index].vertex));
  }

  // The curve the two faces of a met edge share now, running from its first to its last corner.
  void meet(EdgeState &edge) {
    occ::handle<Geom_Surface> sides[2];
    for (int i = 0; i < 2; ++i) {
      sides[i] = bounded(edge, *faces[edge.faces[i]].now);
    }
    const gp_Pnt &first = corners[edge.first].now;
    const gp_Pnt &last = corners[edge.last].now;
    const GeomAPI_IntSS meeting(sides[0], sides[1], Precision::Confusion());
    const double room = 1.e-5 + corners[edge.first].room + corners[edge.last].room;
    for (int i = 1; meeting.IsDone() && i <= meeting.NbLines(); ++i) {
      occ::handle<Geom_Curve> curve = untrimmed(meeting.Line(i));
      const auto at = parameter_on(curve, edge.middle);
      const auto from = parameter_on(curve, first), to = parameter_on(curve, last);
      if (!at || !from || !to || curve->Value(*at).Distance(edge.middle) > room ||
          curve->Value(*from).Distance(first) > room || curve->Value(*to).Distance(last) > room) {
        continue;
      }
      if (take(edge, curve, *from, *to, *at)) {
        return;
      }
    }
    refuse("two faces around the moved ones no longer meet in one curve");
  }

  // Uses `curve` for `edge` when it runs from its first to its last corner past its middle.
  bool take(EdgeState &edge, occ::handle<Geom_Curve> curve, double from, double to, double at) {
    gp_Pnt point;
    gp_Vec tangent;
    curve->D1(at, point, tangent);
    if (tangent.Dot(gp_Vec(edge.along)) < 0.0) {
      from = curve->ReversedParameter(from);
      to = curve->ReversedParameter(to);
      at = curve->ReversedParameter(at);
      curve = curve->Reversed();
    }
    if (!curve->IsPeriodic() && curve->IsClosed() && (edge.closed || from > to)) {
      const auto spline = GeomConvert::CurveToBSplineCurve(curve);
      const double start = curve->FirstParameter(), end = curve->LastParameter();
      if (from - start > Precision::PConfusion() && end - from > Precision::PConfusion()) {
        const auto head = occ::down_cast<Geom_BSplineCurve>(spline->Copy());
        const auto tail = occ::down_cast<Geom_BSplineCurve>(spline->Copy());
        head->Segment(from, end);
        tail->Segment(start, from);
        GeomConvert_CompCurveToBSplineCurve joined(head);
        if (!joined.Add(tail, 1.e-5, true)) {
          return false;
        }
        curve = joined.BSplineCurve();
      }
      from = curve->FirstParameter();
      const auto ends = parameter_on(curve, corners[edge.last].now);
      if (!ends) {
        return false;
      }
      to = edge.closed ? curve->LastParameter() : *ends;
    } else if (curve->IsPeriodic()) {
      const double period = curve->Period();
      to = edge.closed ? from + period : to;
      while (to <= from) {
        to += period;
      }
      while (to > from + period + Precision::PConfusion()) {
        to -= period;
      }
      while (at < from) {
        at += period;
      }
      while (at > from + period) {
        at -= period;
      }
      if (at > to) {
        return false;
      }
    } else if (from >= to || at <= from || at >= to) {
      return false;
    }
    edge.now = curve;
    edge.from = from;
    edge.to = to;
    return true;
  }

  // The part of the surface around `edge`, since the kernel does not meet two unbounded round ones.
  occ::handle<Geom_Surface> bounded(const EdgeState &edge, Projector &side) const {
    const GeomAdaptor_Surface adaptor(side.surface);
    if (adaptor.GetType() != GeomAbs_Cylinder && adaptor.GetType() != GeomAbs_Cone) {
      return side.surface;
    }
    double low = Precision::Infinite(), high = -Precision::Infinite();
    for (const gp_Pnt &point : {corners[edge.first].now, corners[edge.last].now, edge.middle}) {
      const double v = side.uv(point).Y();
      low = std::min(low, v);
      high = std::max(high, v);
    }
    const double radius = adaptor.GetType() == GeomAbs_Cylinder ? adaptor.Cylinder().Radius()
                                                                 : std::abs(adaptor.Cone().RefRadius());
    const double around = high - low + 4.0 * radius + 1.0;
    double from = low - around, to = high + around;
    if (adaptor.GetType() == GeomAbs_Cone) {
      const double tip = -adaptor.Cone().RefRadius() / std::sin(adaptor.Cone().SemiAngle());
      (tip < low ? from : to) = tip < low ? std::max(from, tip) : std::min(to, tip);
    }
    return new Geom_RectangularTrimmedSurface(side.surface, from, to, false);
  }

  bool touched(const EdgeState &edge) const {
    return std::any_of(edge.faces.begin(), edge.faces.end(), [&](int f) { return faces[f].role != Role::Still; }) ||
           corners[edge.first].any_moved || corners[edge.last].any_moved;
  }

  // The surface of the face at `index` as the new one stores it.
  occ::handle<Geom_Surface> stored(int index, TopLoc_Location &location) const {
    const FaceState &face = faces[index];
    if (face.role != Role::Still) {
      location.Identity();
      return carried(BRep_Tool::Surface(face.face), face.trsf);
    }
    return BRep_Tool::Surface(face.face, location);
  }

  void build_edges() {
    // Every edge of a face stores its curve on the same surface object.
    for (int i = 0; i < static_cast<int>(faces.size()); ++i) {
      TopLoc_Location location;
      const auto surface = stored(i, location);
      surfaces.emplace_back(surface, location);
    }
    for (EdgeState &edge : edges) {
      if (!touched(edge)) {
        made.Bind(edge.edge, edge.edge);
        continue;
      }
      if (edge.carrier == NONE) {
        meet(edge);
      }
      TopoDS_Edge result;
      builder.MakeEdge(result);
      const double tolerance = std::max(BRep_Tool::Tolerance(edge.edge), Precision::Confusion());
      double from = edge.from, to = edge.to;
      if (edge.degenerate) {
        BRep_Tool::Range(edge.edge, from, to);
        builder.Degenerated(result, true);
      } else {
        builder.UpdateEdge(result, edge.now, tolerance);
      }
      builder.Add(result, corner_at(edge.first).Oriented(TopAbs_FORWARD));
      builder.Add(result, corner_at(edge.last).Oriented(TopAbs_REVERSED));
      for (size_t i = 0; i < edge.faces.size(); ++i) {
        put_on_face(edge, i, result, tolerance);
      }
      builder.Range(result, from, to);
      if (!edge.degenerate) {
        builder.SameRange(result, true);
        builder.SameParameter(result, false);
        BRepLib::SameParameter(result, Precision::Confusion());
        reach(edge, result);
      }
      made.Bind(edge.edge, result);
    }
  }

  // Grows the tolerance of the corners until the ends of `result` lie in them.
  void reach(const EdgeState &edge, const TopoDS_Edge &result) {
    const double tolerance = BRep_Tool::Tolerance(result);
    for (const auto &[index, at] : {std::make_pair(edge.first, edge.from), std::make_pair(edge.last, edge.to)}) {
      const double gap = edge.now->Value(at).Distance(corners[index].now);
      if (gap > 1.e-4) {
        refuse("an edge misses its corner");
      }
      if (corners[index].any_moved) {
        builder.UpdateVertex(corner_at(index), std::max(tolerance, gap * 1.01));
      }
    }
  }

  void put_on_face(const EdgeState &edge, size_t side, const TopoDS_Edge &result, double tolerance) {
    const FaceState &face = faces[edge.faces[side]];
    const auto &[surface, location] = surfaces[edge.faces[side]];
    const bool same_curve =
        edge.carrier == edge.faces[side] ||
        (edge.carrier != NONE && faces[edge.carrier].role == face.role && face.role != Role::Spun);
    double first = 0.0, last = 0.0;
    const auto kept = [&](const TopoDS_Edge &old) -> occ::handle<Geom2d_Curve> {
      occ::handle<Geom2d_Curve> curve = BRep_Tool::CurveOnSurface(old, face.face, first, last);
      if (curve.IsNull()) {
        return curve;
      }
      if (const auto trimmed = occ::down_cast<Geom2d_TrimmedCurve>(curve)) {
        curve = trimmed->BasisCurve();
      }
      return occ::down_cast<Geom2d_Curve>(curve->Copy());
    };
    if (edge.faces.size() == 1 && BRep_Tool::IsClosed(edge.edge, face.face)) {
      builder.UpdateEdge(result, kept(edge.edge), kept(TopoDS::Edge(edge.edge.Reversed())), surface, location,
                         tolerance);
      builder.Continuity(result, surface, surface, location, location, GeomAbs_CN);
      return;
    }
    if (GeomAdaptor_Surface(surface).GetType() == GeomAbs_Plane) {
      return;
    }
    if (same_curve) {
      const occ::handle<Geom2d_Curve> curve = kept(edge.edge);
      const bool long_enough = !curve.IsNull() && (curve->IsPeriodic() ||
                                                   (curve->FirstParameter() <= edge.from + Precision::PConfusion() &&
                                                    curve->LastParameter() >= edge.to - Precision::PConfusion()));
      if (long_enough || (edge.degenerate && !curve.IsNull())) {
        builder.UpdateEdge(result, curve, surface, location, tolerance);
        if (edge.degenerate) {
          builder.Range(result, surface, location, first, last);
        }
        return;
      }
    }
    const occ::handle<Geom_Surface> world = faces[edge.faces[side]].now->surface;
    occ::handle<Geom2d_Curve> curve;
    double reached = Precision::Confusion();
    try {
      curve = GeomProjLib::Curve2d(edge.now, edge.from, edge.to, world, reached);
    } catch (const Standard_Failure &) {
      curve.Nullify();
    }
    if (curve.IsNull()) {
      const occ::handle<ShapeConstruct_ProjectCurveOnSurface> projection = new ShapeConstruct_ProjectCurveOnSurface();
      projection->Init(world, Precision::Confusion());
      projection->Perform(edge.now, edge.from, edge.to, curve);
    }
    if (curve.IsNull()) {
      refuse("a new edge does not lie on its face");
    }
    gp_Pnt2d at = curve->Value((edge.from + edge.to) / 2.0);
    const gp_Pnt2d wanted = uv_of(edge, side, (edge.from + edge.to) / 2.0);
    gp_Vec2d shift(0.0, 0.0);
    if (world->IsUPeriodic()) {
      shift.SetX(nearest_turn(at.X(), wanted.X(), world->UPeriod()) - at.X());
    }
    if (world->IsVPeriodic()) {
      shift.SetY(nearest_turn(at.Y(), wanted.Y(), world->VPeriod()) - at.Y());
    }
    curve->Translate(shift);
    check_seam(face, edge, curve);
    builder.UpdateEdge(result, curve, surface, location, tolerance);
  }

  static void check_seam(const FaceState &face, const EdgeState &edge, const occ::handle<Geom2d_Curve> &curve) {
    constexpr int SAMPLES = 16;
    constexpr double ROOM = 1.e-6;
    const auto beyond = [](double at, const std::optional<std::pair<double, double>> &seam) {
      return seam && (at < seam->first - ROOM || at > seam->second + ROOM);
    };
    for (int i = 0; i <= SAMPLES; ++i) {
      const gp_Pnt2d at = curve->Value(edge.from + (edge.to - edge.from) * i / SAMPLES);
      if (beyond(at.X(), face.seam_u) || beyond(at.Y(), face.seam_v)) {
        throw SeamCrossed{};
      }
    }
  }

  // Where the point of `edge` at `at` lies on its face, on the same turn as its tracked middle.
  gp_Pnt2d uv_of(const EdgeState &edge, size_t side, double at) {
    Projector &surface = *faces[edge.faces[side]].now;
    const auto middle = parameter_on(edge.now, edge.middle);
    gp_Pnt2d uv = edge.uv[side];
    constexpr int WALK = 16;
    for (int i = 1; middle && i <= WALK; ++i) {
      double start = *middle;
      if (edge.now->IsPeriodic()) {
        start = nearest_turn(start, (edge.from + edge.to) / 2.0, edge.now->Period());
      }
      gp_Pnt2d next = surface.uv(edge.now->Value(start + (at - start) * i / WALK));
      if (surface.surface->IsUPeriodic()) {
        next.SetX(nearest_turn(next.X(), uv.X(), surface.surface->UPeriod()));
      }
      if (surface.surface->IsVPeriodic()) {
        next.SetY(nearest_turn(next.Y(), uv.Y(), surface.surface->VPeriod()));
      }
      uv = next;
    }
    return uv;
  }

  TopoDS_Shape rebuilt(const TopoDS_Shape &shape) {
    if (const TopoDS_Shape *known = made.Seek(shape)) {
      return known->Oriented(shape.Orientation());
    }
    bool same = true;
    std::vector<TopoDS_Shape> parts;
    for (TopoDS_Iterator it(shape, false, true); it.More(); it.Next()) {
      parts.push_back(rebuilt(it.Value()));
      same &= parts.back().IsSame(it.Value());
    }
    TopoDS_Shape result;
    if (shape.ShapeType() == TopAbs_FACE) {
      const int index = face_index.FindIndex(shape) - 1;
      if (same && faces[index].role == Role::Still) {
        result = shape;
      } else {
        TopoDS_Face face;
        const auto &[surface, location] = surfaces[index];
        builder.MakeFace(face, surface, location, BRep_Tool::Tolerance(faces[index].face));
        builder.NaturalRestriction(face, BRep_Tool::NaturalRestriction(faces[index].face));
        result = face;
      }
    } else if (same) {
      result = shape;
    } else {
      result = shape.EmptyCopied();
      result.Location(TopLoc_Location());
    }
    if (!result.IsSame(shape)) {
      result.Orientation(TopAbs_FORWARD);
      for (const TopoDS_Shape &part : parts) {
        builder.Add(result, part);
      }
      result.Closed(shape.Closed());
    }
    made.Bind(shape, result);
    return result.Oriented(shape.Orientation());
  }

  TopoDS_Shape solid;
  Motion motion;
  NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> moved;
  Ancestors faces_of_edge, faces_of_corner, edges_of_corner;
  NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> face_index;
  std::vector<FaceState> faces;
  std::vector<EdgeState> edges;
  std::vector<CornerState> corners;
  std::vector<std::pair<occ::handle<Geom_Surface>, TopLoc_Location>> surfaces;
  NCollection_DataMap<TopoDS_Shape, TopoDS_Shape, TopTools_ShapeMapHasher> made;
  NCollection_List<TopoDS_Shape> images;
  BRep_Builder builder;
};
} // namespace

ShapeOperation ShapeOperation::move_faces(const Shape &solid, const ShapeList &faces, const geom::Axis &axis,
                                          double amount, bool turns) {
  ShapeOperation op;
  op.maker = std::make_unique<FaceMove>(solid.shape, faces, Motion{axis.axis, amount, turns});
  op.maker->Build();
  return op;
}

bool edge_follows(const Edge &edge, const Face &moved, const Face &still, const geom::Axis &axis, double amount,
                  bool turns) {
  double from = 0.0, to = 0.0;
  const occ::handle<Geom_Curve> curve = BRep_Tool::Curve(edge.edge, from, to);
  if (curve.IsNull()) {
    return false;
  }
  const Motion motion{axis.axis, amount, turns};
  const auto throughout = [&](const auto &fits) {
    return std::all_of(std::begin(SHARES), std::end(SHARES), [&](double share) { return fits(motion.at(share)); });
  };
  const auto from_moved = untrimmed(BRep_Tool::Surface(moved.face));
  const auto on_still = untrimmed(BRep_Tool::Surface(still.face));
  return throughout([&](const gp_Trsf &t) { return lies_on(curve, from, to, t, on_still, gp_Trsf()); }) ||
         throughout([&](const gp_Trsf &t) { return lies_on(curve, from, to, gp_Trsf(), from_moved, t); });
}

bool face_slides(const Face &face, const geom::Axis &axis, double amount, bool turns) {
  const Motion motion{axis.axis, amount, turns};
  const auto surface = untrimmed(BRep_Tool::Surface(face.face));
  for (TopExp_Explorer it(face.face, TopAbs_EDGE); it.More(); it.Next()) {
    double from = 0.0, to = 0.0;
    const occ::handle<Geom_Curve> curve = BRep_Tool::Curve(TopoDS::Edge(it.Current()), from, to);
    for (const double share : SHARES) {
      if (!curve.IsNull() && !lies_on(curve, from, to, motion.at(share), surface, gp_Trsf())) {
        return false;
      }
    }
  }
  return true;
}

} // namespace occara::shape
